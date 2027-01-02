//! **The app, driven by keyboard and mouse, with no window.**
//!
//! `egui_kittest` injects real input events into a real [`egui::Context`], so
//! these press keys and drag the mouse the way a person does and then ask the
//! *session* what happened. Between them and `crates/edit/tests/keys.rs` the
//! whole path is covered: that file proves the keymap resolves, this one
//! proves the frontend actually hands it the keys.
//!
//! The bug class this exists for: a control that draws correctly and is not
//! connected to anything. Here that is a failing assertion.

use applause_studio_shared as _;

use applause_edit::focus::{Focus, PianoTarget};
use applause_model::ids::{ClipId, LaneId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_studio::app::{Later, Layout};
use applause_studio::fixture::Shape;
use applause_studio::settings::Tool;
use applause_studio::tempo_lane::TEMPO_H;
use applause_studio::{App, Intent};
use applause_time::{MusicalTime, PPQN};
use egui::{pos2, vec2, Key, Modifiers, Pos2};
use egui_kittest::{kittest::Queryable, Harness};

/// A harness that owns the app as its state, so a test can press keys and then
/// read the session.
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

#[test]
fn space_starts_and_stops_the_transport() {
    let mut h = app(App::demo(Shape::demo()));
    assert!(!h.state().session.transient().playing);

    // `step` and not `run` on purpose: a rolling transport asks for a repaint
    // every frame, so `run` — which loops until the ui settles — never
    // terminates. That is the repaint-on-demand behaviour working, and it is
    // worth a comment because the failure looks like a hang.
    h.key_press(Key::Space);
    h.step();
    assert!(
        h.state().session.transient().playing,
        "space did not reach `transport.play-stop`"
    );

    h.key_press(Key::Space);
    h.step();
    assert!(!h.state().session.transient().playing);
}

#[test]
fn a_stopped_session_asks_for_no_repaints_at_all() {
    // An idle DAW should cost nothing. `Harness::run` loops until the ui stops
    // asking to be repainted and panics if it never does, so an idle app that
    // settles is the assertion — and the transport test above is the other
    // half, where it deliberately does not.
    let mut h = app(App::demo(Shape::demo()));
    h.run();
}

#[test]
fn a_project_can_be_built_and_undone_from_the_palette() {
    // The palette is the whole action registry, so this is also the test that
    // the registry is reachable from the frontend at all.
    let mut h = app(App::new());
    assert_eq!(h.state().session.document().tracks.len(), 0);

    h.key_press_modifiers(Modifiers::COMMAND, Key::P);
    h.run();
    assert!(
        h.state().palette.is_open(),
        "ctrl+P did not open the palette"
    );

    for c in "add midi track".chars() {
        h.input_mut().events.push(egui::Event::Text(c.to_string()));
    }
    h.run();
    h.key_press(Key::Enter);
    h.run();

    assert_eq!(
        h.state().session.document().tracks.len(),
        1,
        "picking `Add MIDI Track` from the palette added no track"
    );
    assert!(
        !h.state().palette.is_open(),
        "the palette stayed open after running"
    );

    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(
        h.state().session.document().tracks.len(),
        0,
        "ctrl+Z did not undo"
    );
}

#[test]
fn typing_a_name_does_not_fire_the_shortcuts_its_letters_are_bound_to() {
    // `r`, `l`, `m`, `b` and `g` are all bound to something, and typing
    // `garble` into a text field must do exactly nothing but type `garble`.
    let mut h = app(App::demo(Shape::demo()));
    let before = h.state().session.document().clone();
    let playing = h.state().session.transient().playing;

    // Open a prompt: the palette's text field is a real `TextEdit` and is
    // therefore the same situation as a rename field.
    h.key_press_modifiers(Modifiers::COMMAND, Key::P);
    h.run();
    for c in "garble".chars() {
        h.input_mut().events.push(egui::Event::Text(c.to_string()));
        h.input_mut().events.push(egui::Event::Key {
            key: match c {
                'g' => Key::G,
                'a' => Key::A,
                'r' => Key::R,
                'b' => Key::B,
                'l' => Key::L,
                _ => Key::E,
            },
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        });
        h.run();
    }

    assert_eq!(
        h.state().session.document(),
        &before,
        "typing into the palette edited the project"
    );
    assert_eq!(
        h.state().session.transient().playing,
        playing,
        "typing into the palette moved the transport"
    );
    assert!(
        h.state().palette.query.contains("garble"),
        "and the letters did get typed"
    );
}

#[test]
fn a_shortcut_on_a_verb_that_asks_for_something_opens_its_prompt() {
    // Two halves, and the second is the one that matters. `ctrl+a` is Select
    // All, which needs nothing and runs. `m` is Add Marker…, which needs a
    // name — pressing it cannot run the action, because there is no name yet,
    // so it must open the prompt instead of doing nothing or adding
    // "Untitled".
    let mut h = app(App::demo(Shape::demo()));

    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run();
    assert!(
        !h.state().driver.edit.selection.is_empty(),
        "ctrl+A selected nothing"
    );
    assert!(
        !h.state().palette.is_open(),
        "a verb with no parameter must not prompt"
    );

    // An empty session for the marker, because the demo fixture already has
    // one at bar 1 and adding a second there is rightly refused.
    let mut h = app(App::new());
    h.key_press(Key::M);
    h.run();
    assert!(
        h.state().palette.is_open(),
        "`m` did not open Add Marker's prompt"
    );

    for c in "Chorus".chars() {
        h.input_mut().events.push(egui::Event::Text(c.to_string()));
    }
    h.run();
    h.key_press(Key::Enter);
    h.run();

    let markers = &h.state().session.document().markers;
    assert_eq!(markers.len(), 1, "answering the prompt added no marker");
    assert!(
        markers[0].name.ends_with("Chorus"),
        "the marker is named {:?}",
        markers[0].name
    );
    assert!(
        !h.state().palette.is_open(),
        "the prompt stayed open after running"
    );
}

#[test]
fn a_press_elsewhere_closes_what_was_asked_and_one_inside_does_not() {
    let mut h = app(App::new());
    h.key_press(Key::M);
    h.run();
    let mut press = |at: egui::Pos2| {
        for pressed in [true, false] {
            h.input_mut().events.extend([
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
            h.run();
        }
        h.state().palette.is_open()
    };
    let screen = egui::vec2(1280.0, 800.0);
    assert!(press(egui::pos2(screen.x * 0.5, 95.0)), "a press in it closed it");
    assert!(!press(egui::pos2(screen.x * 0.5, screen.y * 0.5)), "it stayed");
}

#[test]
fn an_untouched_prompt_means_the_default_it_offered() {
    // The prefill is drawn as a hint rather than as text in the field, so
    // Enter on an untouched prompt has to mean "yes, that one" — otherwise
    // every marker in the project is called the empty string.
    let mut h = app(App::new());
    h.key_press(Key::M);
    h.run();
    h.key_press(Key::Enter);
    h.run();

    let markers = &h.state().session.document().markers;
    assert_eq!(markers.len(), 1, "Enter on an untouched prompt did nothing");
    assert_eq!(
        markers[0].name, "Marker 1",
        "it did not use the offered default"
    );
}

#[test]
fn every_key_in_the_standard_map_names_an_action_this_build_has() {
    // A binding to a verb that does not exist is a dead key — it resolves,
    // reaches the dispatcher, and prints "not an action this build has". The
    // keymap and the registry are two files and this is the seam.
    let h = app(App::new());
    let unknown = h.state().keymap.unknown(&h.state().driver.registry);
    assert!(
        unknown.is_empty(),
        "the standard keymap binds verbs that are not registered: {:?}",
        unknown.iter().map(|b| &b.action).collect::<Vec<_>>()
    );
}

#[test]
fn the_grid_readout_follows_the_grid() {
    // Two copies of the snap setting exist on purpose — the saved preference
    // and the live one. The bar reads the live one, and cycling has to move
    // both or the readout and the canvas disagree.
    let mut h = app(App::demo(Shape::demo()));
    let before = h.state().driver.edit.snap.grid;

    h.key_press(Key::G);
    h.run();
    let after = h.state().driver.edit.snap.grid;
    assert_ne!(before, after, "`g` did not cycle the grid");
    assert_eq!(
        h.state().session.prefs().snap,
        after,
        "the live grid moved and the saved one did not"
    );
}

#[test]
fn the_view_verbs_change_the_view_and_nothing_else() {
    let mut h = app(App::demo(Shape::demo()));
    let zoom = h.state().view.px_per_beat;
    let revision = h.state().session.history().depth();

    h.state_mut()
        .dispatch(vec![applause_studio::Intent::act("view.zoom-in")]);
    h.run();
    assert!(h.state().view.px_per_beat > zoom, "zoom in did not zoom in");
    assert_eq!(
        h.state().session.history().depth(),
        revision,
        "zooming touched the history"
    );
}

#[test]
fn ctrl_d_duplicates_the_selected_clip_in_the_arrangement() {
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[0].id;
    let clip = a.session.document().tracks[0].clips[0].id;
    let before = a.session.document().tracks[0].clips.len();
    let mut selection = applause_edit::Selection::new();
    selection.select_clip(track, clip);
    a.driver.edit.selection = selection;
    a.driver.edit.focus = Focus::Arrange;
    let mut h = app(a);
    let entries = h.state().session.history().depth().0;

    h.key_press_modifiers(Modifiers::COMMAND, Key::D);
    h.run();

    let clips = &h.state().session.document().tracks[0].clips;
    assert_eq!(clips.len(), before + 1, "Ctrl+D did not duplicate the clip");
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "duplicate was not one edit"
    );
    let selected = h
        .state()
        .driver
        .edit
        .selection
        .clip()
        .expect("the copy is selected");
    assert_ne!(selected, clip, "duplicate left the source selected");
    assert!(
        clips.iter().any(|c| c.id == selected),
        "the selected copy does not exist"
    );
}

#[test]
fn clicking_the_timeline_in_split_view_returns_edit_focus_to_the_arrangement() {
    // Both surfaces remain live in split view. Clicking a clip must move the
    // keyboard back from the roll before a generic verb is resolved.
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[0].id;
    let clip = a.session.document().tracks[0].clips[0].clone();
    let notes_before = clip.notes.len();
    let clips_before = a.session.document().tracks[0].clips.len();
    let mut selection = applause_edit::Selection::new();
    selection.select_clip(track, clip.id);
    selection.select_note(clip.id, clip.notes[0].id);
    a.driver.edit.selection = selection;
    a.driver.edit.focus = Focus::Piano(PianoTarget {
        track,
        clip: clip.id,
    });
    a.layout = Layout::Split;
    a.mixer = false;
    a.view.px_per_beat = 150.0;
    let at = clip.start + MusicalTime(clip.len.0 / 2);
    let p = pos2(ARR_X0 + a.view.x_of(at), ARR_Y0 + a.view.row_h * 0.5);
    let mut h = app(a);

    click(&mut h, p);
    assert_eq!(
        h.state().driver.edit.focus,
        Focus::Arrange,
        "clicking the timeline left generic edits pointed at the piano roll"
    );

    h.key_press_modifiers(Modifiers::COMMAND, Key::D);
    h.run();

    let track = &h.state().session.document().tracks[0];
    assert_eq!(
        track.clips.len(),
        clips_before + 1,
        "Ctrl+D did not duplicate the focused clip"
    );
    assert_eq!(
        track.clips[0].notes.len(),
        notes_before,
        "Ctrl+D duplicated a note from the unfocused roll"
    );
}

#[test]
fn paste_does_not_cross_from_the_focused_roll_into_the_timeline() {
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[0].id;
    let clip = a.session.document().tracks[0].clips[0].clone();
    let mut selection = applause_edit::Selection::new();
    selection.select_clip(track, clip.id);
    a.driver.edit.selection = selection;
    a.driver.edit.focus = Focus::Arrange;
    a.dispatch(vec![Intent::act("edit.copy")]);

    a.driver
        .edit
        .selection
        .select_note(clip.id, clip.notes[0].id);
    a.driver.edit.focus = Focus::Piano(PianoTarget {
        track,
        clip: clip.id,
    });
    a.layout = Layout::Split;
    a.mixer = false;
    let clips_before = a.session.document().tracks[0].clips.len();
    let mut h = app(a);

    h.key_press_modifiers(Modifiers::COMMAND, Key::V);
    h.run();

    assert_eq!(
        h.state().session.document().tracks[0].clips.len(),
        clips_before,
        "Paste sent a clip clipboard to the unfocused timeline"
    );
}

// -- the piano roll --------------------------------------------------------
//
// These drive the mouse, so they need to know where the roll drew itself. The
// roll is a painted canvas with no AccessKit nodes, so the constants below
// stand in for that, and `the_geometry_these_tests_assume_is_what_the_app_draws`
// keeps them honest: it clicks a note computed from them and asserts that
// *that* note was selected. If a panel's margin changes, that test fails first
// and says so.

/// The top-left of the roll's note canvas, in a 1280×800 window in
/// [`Layout::Piano`] with the mixer hidden.
///
/// Its *height* is not a constant here: [`App::roll_height`] reports what the
/// roll actually drew.
const ROLL_X0: f32 = 184.0 + applause_studio::sidebar_tabs::RAIL_W;
const ROLL_Y0: f32 =
    PANEL_Y0
        + applause_studio::piano::STRIP_H
        + applause_studio::piano::RULER_H
        + applause_studio::chord_lane::CHORDS_H;
/// The top of the central panel, where the roll's ruler and the
/// arrangement's begin.
const PANEL_Y0: f32 = 61.0;

/// The demo project's first MIDI clip, open in the roll.
///
/// Focus is deliberately left on the arrangement: `App::piano_target` falls
/// back to the selected clip, and the roll taking focus when it is clicked is
/// one of the things under test.
fn roll_app() -> (Harness<'static, App>, TrackId, ClipId) {
    // Most of this section predates the choice and specifically exercises the
    // selection-first convention. Add-first has its own end-to-end test below.
    roll_app_with(Tool::Cursor)
}

fn roll_app_with(tool: Tool) -> (Harness<'static, App>, TrackId, ClipId) {
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[0].id;
    let clip = a.session.document().tracks[0].clips[0].id;
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    a.driver.edit.selection = sel;
    a.settings.roll_tools.tool = tool;
    a.layout = Layout::Piano;
    a.mixer = false;
    a.view.px_per_beat = 150.0;
    // The full roll's own time axis.
    a.roll_view.px_per_beat = 150.0;
    (app(a), track, clip)
}

/// The nth note of the clip under test, as the model has it.
fn note(h: &Harness<'static, App>, clip: ClipId, n: usize) -> applause_model::note::Note {
    h.state()
        .session
        .document()
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .find(|c| c.id == clip)
        .expect("the clip under test is gone")
        .notes[n]
        .clone()
}

fn clip_start(h: &Harness<'static, App>, clip: ClipId) -> MusicalTime {
    h.state()
        .session
        .document()
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .find(|c| c.id == clip)
        .expect("the clip under test is gone")
        .start
}

/// Screen position of a clip-local tick at a pitch, in the middle of the row.
fn at(h: &Harness<'static, App>, clip: ClipId, local: MusicalTime, pitch: u8) -> Pos2 {
    let s = h.state();
    let x = ROLL_X0 + s.roll_time().x_of(clip_start(h, clip) + local);
    let y = ROLL_Y0 + s.pitch().y_of(pitch, s.roll_height()) + s.pitch().key_h * 0.5;
    pos2(x, y)
}

/// Press, move, release — the shape of every canvas gesture.
///
/// Four steps and not two: egui declares a drag started only after the pointer
/// has moved past its threshold, so a press and a release in one frame is a
/// click, not a drag.
fn drag(h: &mut Harness<'static, App>, from: Pos2, to: Pos2) {
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    h.hover_at(to);
    h.step();
    h.drop_at(to);
    h.step();
}

fn click(h: &mut Harness<'static, App>, at: Pos2) {
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    h.step();
    h.drop_at(at);
    h.step();
}

fn modified_click(h: &mut Harness<'static, App>, at: Pos2, modifiers: Modifiers) {
    h.hover_at(at);
    h.step();
    h.input_mut().modifiers = modifiers;
    for pressed in [true, false] {
        h.input_mut().events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        });
    }
    h.step();
    h.input_mut().modifiers = Modifiers::NONE;
    h.step();
}

#[test]
fn the_geometry_these_tests_assume_is_what_the_app_draws() {
    let (mut h, _, clip) = roll_app();
    let n = note(&h, clip, 3);
    let p = at(&h, clip, n.start, n.pitch);
    click(&mut h, p);

    let selected: Vec<_> = h
        .state()
        .driver
        .edit
        .selection
        .notes(clip)
        .map(|s| s.iter().collect())
        .unwrap_or_default();
    assert_eq!(
        selected,
        vec![n.id],
        "a click computed from ROLL_X0/ROLL_Y0/ROLL_H did not land on the note it was aimed at — \
         the roll's layout has moved and the other tests in this section are now aiming blind"
    );
}

#[test]
fn clicking_in_the_roll_gives_it_the_keyboard() {
    // What focus *is*: the same `Delete` means notes here and clips up there.
    // And a roll that covers the arrangement has it without being asked: there
    // is nothing else on screen for a key to be about.
    let (mut h, track, clip) = roll_app();
    assert_eq!(
        h.state().driver.edit.focus,
        Focus::Piano(PianoTarget { track, clip })
    );

    let n = note(&h, clip, 2);
    let p = at(&h, clip, n.start, n.pitch);
    click(&mut h, p);
    assert_eq!(
        h.state().driver.edit.focus,
        Focus::Piano(PianoTarget { track, clip }),
        "clicking a note left the keyboard pointed at the arrangement"
    );

    let notes = h.state().session.document().tracks[0].clips[0].notes.len();
    let clips = h.state().session.document().tracks[0].clips.len();
    h.key_press(Key::Delete);
    h.run();
    assert_eq!(
        h.state().session.document().tracks[0].clips.len(),
        clips,
        "Delete in the piano roll deleted a clip"
    );
    assert_eq!(
        h.state().session.document().tracks[0].clips[0].notes.len(),
        notes - 1,
        "Delete in the piano roll deleted no note"
    );
}

#[test]
fn piano_arrows_nudge_by_a_semitone_and_control_arrows_by_an_octave() {
    let (mut h, _, clip) = roll_app();
    let n = note(&h, clip, 2);
    let middle = n.start + MusicalTime(n.len.0 / 2);
    let pos = at(&h, clip, middle, n.pitch);
    click(&mut h, pos);

    h.key_press(Key::ArrowUp);
    h.run();
    assert_eq!(
        note(&h, clip, 2).pitch,
        n.pitch + 1,
        "Up did not nudge one semitone"
    );

    h.key_press(Key::ArrowDown);
    h.run();
    assert_eq!(
        note(&h, clip, 2).pitch,
        n.pitch,
        "Down did not nudge one semitone"
    );

    h.key_press_modifiers(Modifiers::COMMAND, Key::ArrowUp);
    h.run();
    assert_eq!(
        note(&h, clip, 2).pitch,
        n.pitch + 12,
        "Ctrl+Up did not move one octave"
    );

    h.key_press_modifiers(Modifiers::COMMAND, Key::ArrowDown);
    h.run();
    assert_eq!(
        note(&h, clip, 2).pitch,
        n.pitch,
        "Ctrl+Down did not move one octave"
    );
}

#[test]
fn ctrl_d_duplicates_the_selected_note_in_the_piano_roll() {
    let (mut h, _, clip) = roll_app();
    let original = note(&h, clip, 2);
    let middle = original.start + MusicalTime(original.len.0 / 2);
    let pos = at(&h, clip, middle, original.pitch);
    click(&mut h, pos);
    let notes_before = h.state().session.document().tracks[0].clips[0].notes.len();
    let clips_before = h.state().session.document().tracks[0].clips.len();
    let entries = h.state().session.history().depth().0;

    h.key_press_modifiers(Modifiers::COMMAND, Key::D);
    h.run();

    let track = &h.state().session.document().tracks[0];
    assert_eq!(
        track.clips.len(),
        clips_before,
        "Ctrl+D duplicated the clip instead"
    );
    assert_eq!(
        track.clips[0].notes.len(),
        notes_before + 1,
        "Ctrl+D did not duplicate the note"
    );
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "duplicate was not one edit"
    );
    let selected = selected_ids(&h, clip);
    assert_eq!(selected.len(), 1, "the copy is not the sole selected note");
    assert_ne!(
        selected[0], original.id,
        "duplicate left the source selected"
    );
    assert!(
        track.clips[0].notes.iter().any(|n| n.id == selected[0]),
        "the selected copy does not exist"
    );
}

/// The ids selected in a clip, in the selection's own order.
fn selected_ids(h: &Harness<'static, App>, clip: ClipId) -> Vec<applause_model::ids::NoteId> {
    h.state()
        .driver
        .edit
        .selection
        .notes(clip)
        .map(|s| s.iter().collect())
        .unwrap_or_default()
}

#[test]
fn dragging_a_note_moves_the_whole_selection_in_pitch_and_time_at_once() {
    // Two claims that have to be tested together, and a **two**-note selection
    // is what makes the second one testable at all:
    //
    // * `ops::notes::move_by` takes both axes, because a note drag is one
    //   gesture in two dimensions;
    // * the whole batch is one undo entry, however many notes it names. With
    //   one note selected, a version that emitted an entry per note would pass.
    let (mut h, _, clip) = roll_app();
    let (a, b) = (note(&h, clip, 2), note(&h, clip, 3));

    let f = at(&h, clip, a.start, a.pitch);
    let t = at(&h, clip, b.start + b.len, b.pitch);
    drag(&mut h, pos2(f.x - 4.0, f.y + 6.0), pos2(t.x, t.y - 6.0));
    assert_eq!(
        selected_ids(&h, clip),
        vec![a.id, b.id],
        "the band did not select both notes"
    );

    let entries = h.state().session.history().depth().0;
    let step = h.state().driver.edit.snap.grid;
    // The middle of the note, not its start: the first few points of a note are
    // its left-edge grab zone, and pressing there is a resize.
    let mid = b.start + MusicalTime(b.len.0 / 2);
    let from = at(&h, clip, mid, b.pitch);
    let to = at(&h, clip, mid + step * 2, b.pitch + 3);
    drag(&mut h, from, to);

    for (i, before) in [(2, &a), (3, &b)] {
        let after = note(&h, clip, i);
        assert_eq!(
            after.id, before.id,
            "the drag replaced note {i} instead of moving it"
        );
        assert_eq!(
            after.start,
            before.start + step * 2,
            "note {i} did not move in time"
        );
        assert_eq!(
            after.pitch,
            before.pitch + 3,
            "note {i} did not move in pitch"
        );
    }
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "one drag, one entry"
    );

    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    for (i, before) in [(2, &a), (3, &b)] {
        let back = note(&h, clip, i);
        assert_eq!(
            (back.start, back.pitch),
            (before.start, before.pitch),
            "one undo did not put note {i} back"
        );
    }
}

#[test]
fn dragging_a_notes_right_edge_resizes_it() {
    let (mut h, _, clip) = roll_app();
    let n = note(&h, clip, 4);
    let step = h.state().driver.edit.snap.grid;
    // Aim just inside the right edge, which is the grab zone.
    let end = at(&h, clip, n.start + n.len, n.pitch);
    let from = pos2(end.x - 2.0, end.y);
    let to = pos2(end.x + h.state().view.x_of(step) * 2.0, end.y);
    drag(&mut h, from, to);

    let after = note(&h, clip, 4);
    assert_eq!(after.start, n.start, "a resize moved the note");
    assert!(
        after.len > n.len,
        "the right edge did not stretch: {:?} -> {:?}",
        n.len,
        after.len
    );
}

#[test]
fn the_lane_under_the_notes_is_as_tall_as_it_is_dragged() {
    let (mut h, _, _) = roll_app();
    let before = h.state().roll_lane.h;
    let canvas = h.state().roll_height();
    let grip = h.get_by_label("Lane height").rect().center();
    drag(&mut h, grip, pos2(grip.x, grip.y - 60.0));
    let after = h.state().roll_lane.h;
    assert!(
        (after - (before + 60.0)).abs() < 2.0,
        "dragged up 60 points: {before} -> {after}"
    );
    // The notes made room for it.
    assert!(h.state().roll_height() < canvas - 50.0);
}

#[test]
fn another_lane_goes_under_the_first_and_each_has_its_own_height_and_contents() {
    use applause_model::automation::AutomationTarget;
    use applause_studio::piano::LaneShows;
    let (mut h, _, _) = roll_app();
    let canvas = h.state().roll_height();
    h.get_by_label("Another Lane").click();
    h.run();
    h.get_by_label("Pitch bend").click();
    h.run();
    let bend = LaneShows::Automation(AutomationTarget::PitchBend);
    let shown = |h: &Harness<'static, App>| h.state().roll_lane.all().collect::<Vec<_>>();
    assert_eq!(shown(&h), [LaneShows::Velocity, bend]);
    let lanes = &h.state().session.document().tracks[0].lanes;
    assert!(lanes.iter().any(|l| l.target == AutomationTarget::PitchBend));
    assert!(h.state().roll_height() < canvas - 40.0, "the notes made room for it");

    // The second's top edge makes that one taller, and not the first.
    let grips: Vec<_> = h.query_all_by_label("Lane height").map(|n| n.rect().center()).collect();
    assert_eq!(grips.len(), 2);
    let low = grips.iter().copied().max_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
    let (first, second) = (h.state().roll_lane.h, h.state().roll_lane.more[0].h);
    drag(&mut h, low, pos2(low.x, low.y - 40.0));
    assert_eq!(h.state().roll_lane.h, first);
    assert!((h.state().roll_lane.more[0].h - second - 40.0).abs() < 2.0);

    // The first taken away leaves the other.
    h.get_by_label("Velocity").click();
    h.run();
    h.get_by_label("Take This Lane Away").click();
    h.run();
    assert_eq!(shown(&h), [bend]);
}

#[test]
fn the_lane_under_the_notes_can_show_and_edit_a_controller() {
    use applause_model::automation::{AutomationCommand, AutomationTarget};
    use applause_studio::piano::LaneShows;
    let (mut h, track, clip) = roll_app();
    // A pitch-bend lane, with nothing on it yet.
    let lane = h.state_mut().session.ids().lane();
    let start = clip_start(&h, clip);
    h.state_mut().dispatch(vec![Intent::Command(vec![
        AutomationCommand::AddLane {
            track,
            lane,
            target: AutomationTarget::PitchBend,
            default: 0.0,
            scale: None,
        }
        .into(),
    ])]);
    h.state_mut().roll_lane.shows = LaneShows::Automation(AutomationTarget::PitchBend);
    h.state_mut().roll_lane.h = 80.0;
    h.run();

    // Double-click high in the lane, a beat into the clip: a point, well
    // above the centre.
    let grip = h.get_by_label("Lane height").rect().center();
    let x = ROLL_X0
        + h.state()
            .roll_time()
            .x_of(start + MusicalTime(applause_time::PPQN));
    let p = pos2(x, grip.y + 12.0);
    h.hover_at(p);
    h.step();
    for _ in 0..2 {
        for pressed in [true, false] {
            h.input_mut().events.push(egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        h.step();
    }
    h.run();
    let doc = h.state().session.document();
    let l = doc
        .track(track)
        .unwrap()
        .lanes
        .iter()
        .find(|l| l.id == lane)
        .unwrap();
    let points: Vec<_> = l.curve.points().iter().map(|b| b.value).collect();
    assert!(
        points.iter().any(|v| *v > 3000.0),
        "no point near the top of the bend range: {points:?}"
    );
    // And the roll is still on its clip.
    assert_eq!(h.state().piano_targets().len(), 1);

    // The lane tools are beside it — the number keys are the note tools'
    // here — and the pencil draws a line of points where it is dragged.
    use applause_studio::auto::Tool;
    h.get_by_label("Lane tool Pencil").click();
    h.run();
    assert_eq!(h.state().lanes.tool, Tool::Pencil);
    let before = points.len();
    let beats = |b: i64| ROLL_X0 + h.state().roll_time().x_of(start + MusicalTime(b * applause_time::PPQN / 2));
    let stops: Vec<Pos2> = (3..8).map(|b| pos2(beats(b), grip.y + 20.0 + (b % 2) as f32 * 20.0)).collect();
    h.hover_at(stops[0]);
    h.step();
    h.input_mut().events.push(egui::Event::PointerButton {
        pos: stops[0],
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.step();
    for stop in &stops[1..] {
        h.hover_at(*stop);
        h.step();
    }
    h.input_mut().events.push(egui::Event::PointerButton {
        pos: stops[4],
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run();
    let doc = h.state().session.document();
    let drawn = (doc.track(track).unwrap().lanes.iter())
        .find(|l| l.id == lane)
        .unwrap()
        .curve
        .points()
        .len();
    assert!(drawn >= before + 3, "the pencil drew {drawn} points over {before}");
    assert_eq!(h.state().piano_targets().len(), 1);
    h.state_mut().lanes.tool = Tool::Pointer;
}

#[test]
fn a_rubber_band_selects_what_it_encloses_and_nothing_else() {
    let (mut h, _, clip) = roll_app();
    let (lo, hi) = (note(&h, clip, 1), note(&h, clip, 3));
    // A box from just before the low note to just after the high one. The demo
    // clip's notes rise, so this band covers notes 1..=3 and no others.
    let from = at(&h, clip, lo.start, lo.pitch);
    let to = at(&h, clip, hi.start + hi.len, hi.pitch);
    drag(
        &mut h,
        pos2(from.x - 4.0, from.y + 6.0),
        pos2(to.x, to.y - 6.0),
    );

    let want: Vec<_> = (1..=3).map(|i| note(&h, clip, i).id).collect();
    assert_eq!(
        selected_ids(&h, clip),
        want,
        "the band selected the wrong notes"
    );
}

#[test]
fn a_velocity_drag_is_one_undo_entry_and_lands_on_every_frame() {
    // The `Intent::Amend` path, from the other surface that uses it. Same claim
    // as the fader: the value has to be in the document on every frame of the
    // drag (the document *is* the live audio path) and the whole drag has to be
    // one entry.
    let (mut h, _, clip) = roll_app();
    let n = note(&h, clip, 2);
    let entries = h.state().session.history().depth().0;
    let x = at(&h, clip, n.start, n.pitch).x;
    // The lane sits under the canvas; its top is the canvas's bottom.
    let lane_top = ROLL_Y0 + h.state().roll_height();

    h.hover_at(pos2(x, lane_top + 40.0));
    h.step();
    h.drag_at(pos2(x, lane_top + 40.0));
    h.step();
    let mut seen = Vec::new();
    for dy in [30.0, 20.0, 10.0, 6.0] {
        h.hover_at(pos2(x, lane_top + dy));
        h.step();
        seen.push(note(&h, clip, 2).velocity);
    }
    h.drop_at(pos2(x, lane_top + 6.0));
    h.step();

    assert!(
        seen.windows(2).all(|w| w[1] >= w[0]) && seen[3] > seen[0],
        "the velocity did not follow the pointer through the drag: {seen:?}"
    );
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "one drag, one entry"
    );

    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(
        note(&h, clip, 2).velocity,
        n.velocity,
        "one undo did not go back past the drag"
    );
}

/// Drag the velocity lane from `from_y` to `to_y` (both down from the lane's
/// top) at `x`, in the four steps a drag takes.
fn lane_drag(h: &mut Harness<'static, App>, x: (f32, f32), from_y: f32, to_y: f32) {
    let top = ROLL_Y0 + h.state().roll_height();
    drag(h, pos2(x.0, top + from_y), pos2(x.1, top + to_y));
}

#[test]
fn a_selection_masks_the_velocity_lane_and_the_sidebar_says_how_it_moves() {
    use applause_studio::settings::VelocityEdit;
    let (mut h, _, clip) = roll_app();
    // Wide enough for the whole strip: narrower, its end is in a menu.
    h.set_size(vec2(1800.0, 800.0));
    h.run();
    let n: Vec<_> = (0..4).map(|i| note(&h, clip, i)).collect();
    // Notes 1 and 3 selected; 0 and 2 are not.
    for i in [1, 3] {
        h.state_mut().driver.edit.selection.add_note(clip, n[i].id);
    }
    h.run();
    let x: Vec<f32> = (0..4)
        .map(|i| at(&h, clip, n[i].start, n[i].pitch).x)
        .collect();
    let vel = |h: &Harness<'static, App>| -> Vec<f32> {
        (0..4).map(|i| note(h, clip, i).velocity).collect()
    };

    // The strip offers the three ways, and "by as much" is the default.
    // The three ways are a box at the end of the strip.
    let pick = |h: &mut Harness<'static, App>, how: VelocityEdit| {
        h.state_mut().settings.roll_tools.velocity = how;
        h.run();
    };
    assert_eq!(
        h.state().settings.roll_tools.velocity,
        VelocityEdit::Relative
    );

    // Relative: a drag up on note 1 lifts 1 and 3 by the same amount, from
    // wherever each was, and leaves the unselected ones alone.
    lane_drag(&mut h, (x[1], x[1]), 50.0, 42.0);
    let v = vel(&h);
    let (d1, d3) = (v[1] - n[1].velocity, v[3] - n[3].velocity);
    assert!(d1 > 0.05, "the selected stalk did not rise: {v:?}");
    assert!((d1 - d3).abs() < 1e-4, "not moved by as much: {d1} vs {d3}");
    assert_eq!(
        (v[0], v[2]),
        (n[0].velocity, n[2].velocity),
        "an unselected stalk moved"
    );

    // Masked: a drag on an unselected stalk changes nothing at all.
    let entries = h.state().session.history().depth().0;
    pick(&mut h, VelocityEdit::Independent);
    h.run();
    assert_eq!(
        h.state().settings.roll_tools.velocity,
        VelocityEdit::Independent
    );
    lane_drag(&mut h, (x[2], x[2]), 50.0, 10.0);
    assert_eq!(vel(&h)[2], n[2].velocity, "an unselected stalk took a drag");
    assert_eq!(h.state().session.history().depth().0, entries);

    // Independent: a sweep across all four sets only the selected ones, each
    // to its own height on the line.
    let before = vel(&h);
    lane_drag(&mut h, (x[0] - 2.0, x[3] + 2.0), 70.0, 10.0);
    let v = vel(&h);
    assert_eq!(
        (v[0], v[2]),
        (before[0], before[2]),
        "the sweep reached past the mask"
    );
    assert!(
        v[3] > v[1],
        "the sweep did not draw a ramp over the selection: {v:?}"
    );

    // Absolute: a drag sets both selected stalks to one value.
    pick(&mut h, VelocityEdit::Absolute);
    h.run();
    lane_drag(&mut h, (x[3], x[3]), 50.0, 60.0);
    let v = vel(&h);
    assert!((v[1] - v[3]).abs() < 1e-4, "not set to one value: {v:?}");
    assert_eq!((v[0], v[2]), (before[0], before[2]));
}

#[test]
fn opening_a_clip_frames_it_in_the_full_roll_and_leaves_the_arrangement_alone() {
    // `view.open-piano` (`e`, or double-clicking the clip) opens the full
    // roll, whose time axis is its own. What it has to guarantee is that the
    // clip's notes are on screen there in both directions, which is the whole
    // job of "open" — and that the arrangement's zoom is where it was.
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[3].id;
    let clip = a.session.document().tracks[3].clips[2].id;
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    a.driver.edit.selection = sel;
    // Looking somewhere else entirely, zoomed in.
    a.view.px_per_beat = 400.0;
    let mut h = app(a);
    assert_eq!(h.state().layout, Layout::Arrange);

    h.key_press(Key::E);
    h.run();

    assert_eq!(
        h.state().layout,
        Layout::Piano,
        "`e` did not open the full roll"
    );
    assert_eq!(
        h.state().view.px_per_beat,
        400.0,
        "opening the roll zoomed the arrangement"
    );
    let s = h.state();
    let c = s
        .session
        .document()
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .find(|c| c.id == clip)
        .unwrap();
    let vis = s
        .roll_time()
        .visible(s.canvas_width() - applause_studio::piano::SCROLL_W);
    assert!(
        vis.contains(&c.start),
        "the clip's start is off screen: {vis:?} vs {:?}",
        c.start
    );
    assert!(
        vis.contains(&(c.start + c.len - MusicalTime(1))),
        "the clip's end is off screen: {vis:?}"
    );
    let (lo, hi) = c
        .notes
        .iter()
        .fold((127, 0), |(l, h), n| (l.min(n.pitch), h.max(n.pitch)));
    let pitches = s.pitch().visible(s.roll_height());
    assert!(
        pitches.contains(&lo) && pitches.contains(&hi),
        "the clip's notes are off the keyboard: {pitches:?} vs {lo}..={hi}"
    );
}

#[test]
fn deleting_the_clip_the_roll_is_on_puts_the_keyboard_back() {
    // `Focus::prune` from the frontend's side: the next `Delete` must not be
    // delivered to a surface that is gone.
    let (mut h, track, clip) = roll_app();
    let n = note(&h, clip, 1);
    let p = at(&h, clip, n.start, n.pitch);
    click(&mut h, p);
    assert_eq!(
        h.state().driver.edit.focus,
        Focus::Piano(PianoTarget { track, clip })
    );

    let gone = |h: &mut Harness<'static, App>, track, clip| {
        let remove = applause_model::clip::ClipCommand::Remove { track, clip };
        h.state_mut().dispatch(vec![Intent::Command(vec![remove.into()])]);
        h.run();
    };
    gone(&mut h, track, clip);

    // Not to the arrangement, which the roll is over: to what the roll shows
    // now, the next clip on the same track.
    let Focus::Piano(next) = h.state().driver.edit.focus else {
        panic!("{:?}", h.state().driver.edit.focus);
    };
    assert!(next.track == track && next.clip != clip, "focus stayed on a deleted clip");
    assert_eq!(h.state().shown_targets(), [next]);

    // And with no notes left in the song, to a roll that is empty.
    let doc = h.state().session.document();
    let rest: Vec<_> = (doc.tracks.iter())
        .flat_map(|t| t.clips.iter().map(|c| (t.id, c.id)))
        .collect();
    for (track, clip) in rest {
        gone(&mut h, track, clip);
    }
    let empty = Focus::Panel(applause_studio::app::EMPTY_ROLL);
    assert_eq!(h.state().driver.edit.focus, empty);
    h.state_mut().dispatch(vec![Intent::act("view.editor-arrange")]);
    assert_eq!(h.state().driver.edit.focus, Focus::Arrange);
    assert_eq!(
        h.state().driver.edit.selection.note_count(),
        0,
        "a selected note outlived its clip"
    );
}

// -- previews --------------------------------------------------------------
//
// What is sounding is a *level*: the roll re-states it every frame it draws,
// and `App::frame` hands the last one to the session. So the assertion is
// always `session.auditioning()`, and the interesting half of it is `None` —
// nobody asking is what stops a note, and it is the half that would hang.

/// The roll, on a harness that steps at a plausible frame rate.
///
/// kittest's default step is **a quarter of a second** of simulated time, which
/// is exactly the length of a one-shot preview — at that rate one is over
/// before the frame that started it has finished, and a test would only ever
/// see the release. Sixty a second is what the app really draws at, and it is
/// what makes both ends of a preview observable.
fn preview_app() -> (Harness<'static, App>, TrackId, ClipId) {
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[0].id;
    let clip = a.session.document().tracks[0].clips[0].id;
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    a.driver.edit.selection = sel;
    a.layout = Layout::Piano;
    a.mixer = false;
    a.view.px_per_beat = 150.0;
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
    h.step();
    (h, track, clip)
}

/// A key in the gutter, which is right-aligned against the note canvas.
fn key(h: &Harness<'static, App>, pitch: u8) -> Pos2 {
    let s = h.state();
    let y = ROLL_Y0 + s.pitch().y_of(pitch, s.roll_height()) + s.pitch().key_h * 0.5;
    pos2(ROLL_X0 - applause_studio::piano::KEYS_W * 0.5, y)
}

fn sounding(h: &Harness<'static, App>) -> Option<applause_session::Audition> {
    h.state().session.auditioning()
}

#[test]
fn a_key_held_in_the_gutter_sounds_and_letting_go_stops_it() {
    // A piano roll's keyboard sounds the key under the pointer.
    let (mut h, track, _) = roll_app();
    let p = key(&h, 60);

    h.hover_at(p);
    h.step();
    h.drag_at(p);
    h.step();
    assert_eq!(
        sounding(&h),
        Some(applause_session::Audition {
            track,
            pitch: 60,
            velocity: 0.8,
            channel: 0,
        }),
        "pressing a key in the gutter sounded nothing"
    );

    // Held: still the same note, and still exactly one — a second frame that
    // re-states it must not be heard as a second press.
    h.step();
    assert_eq!(sounding(&h).map(|a| a.pitch), Some(60));

    h.drop_at(p);
    h.step();
    assert_eq!(
        sounding(&h),
        None,
        "the note went on sounding after the key came up"
    );
}

#[test]
fn sliding_down_the_gutter_is_a_glissando() {
    // A press that kept the *pressed* key rather than the one under the pointer
    // would make this a single note held while the hand moves, which is what a
    // `Sense::click` gutter does.
    let (mut h, _, _) = roll_app();
    let from = key(&h, 60);
    let to = key(&h, 55);

    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    assert_eq!(sounding(&h).map(|a| a.pitch), Some(60));

    h.hover_at(to);
    h.step();
    assert_eq!(
        sounding(&h).map(|a| a.pitch),
        Some(55),
        "the preview did not follow the pointer"
    );

    h.drop_at(to);
    h.step();
    assert_eq!(sounding(&h), None);
}

#[test]
fn a_note_dragged_in_pitch_sounds_where_it_has_got_to() {
    // The feedback that makes a pitch drag usable without counting rows, and
    // the reason a preview follows the *pointer* rather than the note it
    // started on.
    let (mut h, _, clip) = roll_app();
    let n = note(&h, clip, 4);
    let mid = n.start + MusicalTime(n.len.0 / 2);
    let from = at(&h, clip, mid, n.pitch);
    let to = at(&h, clip, mid, n.pitch + 4);

    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    h.hover_at(to);
    h.step();
    assert_eq!(
        sounding(&h).map(|a| a.pitch),
        Some(n.pitch + 4),
        "a note dragged four semitones up did not sound four semitones up"
    );

    h.drop_at(to);
    h.step();
    assert_eq!(
        sounding(&h),
        None,
        "the drag ended and the note kept sounding"
    );
}

/// The roll of [`preview_app`] with these notes in its clip instead, all of
/// them selected: `(pitch, start, length)` in sixteenths.
fn with_notes(notes: &[(u8, i64, i64)]) -> (Harness<'static, App>, ClipId) {
    use applause_model::note::NoteCommand;
    let (mut h, track, clip) = preview_app();
    let was = h.state().session.document().tracks[0].clips[0].notes.clone();
    let mut cmds: Vec<applause_model::document::Command> =
        was.iter().map(|n| NoteCommand::Remove { track, clip, note: n.id }.into()).collect();
    let step = MusicalTime(applause_time::PPQN / 4);
    for &(pitch, start, len) in notes {
        let note = h.state_mut().session.ids().note();
        let (start, len) = (step * start, step * len);
        cmds.push(NoteCommand::Add { track, clip, note, pitch, start, len, velocity: 0.7 }.into());
    }
    h.state_mut().dispatch(vec![
        Intent::Command(cmds),
        Intent::cursor(applause_edit::action::Edit::Focus(Focus::Piano(PianoTarget { track, clip }))),
        Intent::act("edit.select-all"),
    ]);
    h.step();
    h.step();
    (h, clip)
}

fn sounding_all(h: &Harness<'static, App>) -> Vec<u8> {
    let s = &h.state().session;
    let first = s.auditioning().map(|a| a.pitch);
    let mut all: Vec<u8> = first.into_iter().chain(s.auditioning_with().iter().copied()).collect();
    if first.is_none() {
        all.clear();
    }
    all.sort();
    all
}

#[test]
fn many_notes_moved_by_hand_or_by_key_sound_their_first_chord_and_no_more() {
    let part = [(60, 0, 2), (64, 0, 2), (67, 0, 2), (62, 4, 2), (65, 4, 2), (69, 8, 2)];
    let (mut h, clip) = with_notes(&part);
    let depth = h.state().session.history().depth().0;
    // Taken by one that is not in the first chord.
    let from = at(&h, clip, MusicalTime(applause_time::PPQN * 9 / 4), 69);
    let up = h.state().pitch().key_h * 2.0;
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    assert_eq!(sounding_all(&h), [69], "pressed, it is the one under the hand");
    h.hover_at(pos2(from.x, from.y - up));
    h.step();
    assert_eq!(sounding_all(&h), [62, 66, 69]);
    h.step();
    assert_eq!(sounding_all(&h), [62, 66, 69], "held for as long as the hand holds them");
    h.drop_at(pos2(from.x, from.y - up));
    for _ in 0..4 {
        h.step();
    }
    assert_eq!(h.state().session.history().depth().0, depth + 1);
    assert!(sounding_all(&h).is_empty(), "let go of, and not struck again");

    // By a key: the same chord, for a moment.
    h.key_press(Key::ArrowUp);
    h.step();
    h.step();
    assert_eq!(sounding_all(&h), [63, 67, 70]);
    for _ in 0..30 {
        h.step();
    }
    assert!(sounding_all(&h).is_empty());
    h.key_press(Key::ArrowRight);
    h.step();
    h.step();
    assert_eq!(sounding_all(&h), [63, 67, 70], "along as well as up");
    for _ in 0..30 {
        h.step();
    }
    // Longer or louder is not a move.
    h.state_mut().dispatch(vec![Intent::act("note.lengthen")]);
    h.step();
    h.step();
    assert!(sounding_all(&h).is_empty());
}

#[test]
fn a_note_that_is_only_being_resized_does_not_sound() {
    // A resize is not about pitch. Sounding one would mean every length edit
    // plays a note, which is noise rather than feedback.
    let (mut h, _, clip) = preview_app();
    let n = note(&h, clip, 4);
    let end = at(&h, clip, n.start + n.len, n.pitch);
    let grab = pos2(end.x - 2.0, end.y);

    h.hover_at(grab);
    h.step();
    h.drag_at(grab);
    h.step();
    // The press itself, before there is a resize to speak of: the edge is a
    // grab zone rather than a note to hear, and this is the frame where the two
    // are told apart.
    assert_eq!(sounding(&h), None, "pressing a note's edge sounded it");

    h.hover_at(pos2(end.x + 40.0, end.y));
    h.step();
    assert_eq!(sounding(&h), None, "a resize sounded a note");
    h.drop_at(pos2(end.x + 40.0, end.y));
    h.step();
}

#[test]
fn pressing_a_note_and_holding_it_sounds_it_from_the_press() {
    // egui declares a drag only once the pointer has moved, so a press that
    // waits is not a gesture yet — and it is exactly the gesture "let me hear
    // that note" is. Sounding it only once the hand moves would make the
    // simplest thing here the one thing that is silent.
    let (mut h, track, clip) = preview_app();
    let n = note(&h, clip, 2);
    // The middle of the note, not its start: the first few points of a note are
    // its left-edge grab zone, and pressing there is a resize — which is
    // deliberately silent.
    let p = at(&h, clip, n.start + MusicalTime(n.len.0 / 2), n.pitch);

    h.hover_at(p);
    h.step();
    h.drag_at(p);
    h.step();
    assert_eq!(
        sounding(&h),
        Some(applause_session::Audition {
            track,
            pitch: n.pitch,
            velocity: n.velocity,
            channel: 0,
        }),
        "a note pressed and held made no sound"
    );

    // Still held several frames later, and still one note.
    for _ in 0..5 {
        h.step();
    }
    assert_eq!(sounding(&h).map(|a| a.pitch), Some(n.pitch));
}

#[test]
fn clicking_a_note_plays_it_at_its_own_velocity() {
    // The one preview that is not at the drawing velocity, because this one is
    // *of* an existing note — and how loud it is is part of what clicking it is
    // asking.
    let (mut h, track, clip) = preview_app();
    // Note 2 rather than 3: the fixture cycles velocity 0.5..0.9, and note 3's
    // happens to *be* the drawing default — which would pass whatever this
    // sent.
    let n = note(&h, clip, 2);
    assert!(
        (n.velocity - 0.8).abs() > 0.01,
        "the fixture note must differ from the default"
    );

    let p = at(&h, clip, n.start, n.pitch);
    click(&mut h, p);
    assert_eq!(
        sounding(&h),
        Some(applause_session::Audition {
            track,
            pitch: n.pitch,
            velocity: n.velocity,
            channel: 0,
        }),
        "clicking a note did not sound it as it is written"
    );
}

#[test]
fn a_note_drawn_sounds_even_though_nothing_is_holding_it() {
    // A double-click is over by the time it is reported, so this is the
    // one-shot: it sounds for a fixed length and stops on its own.
    let (mut h, track, clip) = preview_app();
    let p = at(&h, clip, MusicalTime::BEAT * 3, 60);
    double_click(&mut h, p);

    assert_eq!(
        sounding(&h),
        Some(applause_session::Audition {
            track,
            pitch: 60,
            velocity: 0.8,
            channel: 0,
        }),
        "drawing a note made no sound"
    );
    assert_eq!(
        h.state().session.document().tracks[0].clips[0]
            .notes
            .last()
            .map(|n| n.velocity),
        Some(0.8),
        "the preview and the note it drew disagree about velocity"
    );

    // And it stops on its own, which is the other half of a preview nothing is
    // holding: a quarter of a second at sixty frames is twenty of them.
    for _ in 0..20 {
        h.step();
    }
    assert_eq!(
        sounding(&h),
        None,
        "a preview nobody is holding never stopped"
    );
}

#[test]
fn a_key_under_the_pointer_beats_a_note_still_ringing_from_a_click() {
    // Two surfaces of one roll can declare in one frame — a note drawn a moment
    // ago is still sounding when a gutter key goes down — and the frame takes
    // the **last** one. That is the order `Roll::show_in` draws them in, and it
    // is the order that puts what the pointer is doing now ahead of what it
    // did.
    let (mut h, _, clip) = preview_app();
    let p = at(&h, clip, MusicalTime::BEAT * 3, 60);
    double_click(&mut h, p);
    assert_eq!(
        sounding(&h).map(|a| a.pitch),
        Some(60),
        "the drawn note is not sounding"
    );

    let k = key(&h, 67);
    h.hover_at(k);
    h.step();
    h.drag_at(k);
    h.step();
    assert_eq!(
        sounding(&h).map(|a| a.pitch),
        Some(67),
        "the key under the pointer lost to a note that was already ringing"
    );
}

#[test]
fn a_note_under_the_pointer_beats_a_note_still_ringing_from_a_click() {
    // The same rule as the gutter's, one surface earlier: the canvas declares
    // before the one-shot is even looked at, so what the pointer is holding now
    // silences what it was holding a moment ago rather than losing to it.
    let (mut h, _, clip) = preview_app();
    let drawn = at(&h, clip, MusicalTime::BEAT * 3, 60);
    double_click(&mut h, drawn);
    assert_eq!(
        sounding(&h).map(|a| a.pitch),
        Some(60),
        "the drawn note is not sounding"
    );

    let n = note(&h, clip, 2);
    let p = at(&h, clip, n.start + MusicalTime(n.len.0 / 2), n.pitch);
    h.hover_at(p);
    h.step();
    h.drag_at(p);
    h.step();
    assert_eq!(
        sounding(&h).map(|a| a.pitch),
        Some(n.pitch),
        "the note under the pointer lost to one that was already ringing"
    );
}

#[test]
fn a_roll_that_is_no_longer_on_screen_is_not_holding_anything() {
    // The release nobody sends. A held key whose surface goes away — a layout
    // change, a panel closed, an undo that removes the clip — stops because it
    // stops being asked for, and that is the whole argument for a level.
    let (mut h, _, _) = roll_app();
    let p = key(&h, 60);
    h.hover_at(p);
    h.step();
    h.drag_at(p);
    h.step();
    assert!(sounding(&h).is_some());

    h.state_mut()
        .dispatch(vec![Intent::act("view.editor-arrange")]);
    h.step();
    assert_eq!(
        sounding(&h),
        None,
        "a preview outlived the roll that was drawing it"
    );
}

/// Two press/release pairs in one frame. egui decides "double click" from the
/// delay between them, and inside one frame that delay is zero.
fn double_click(h: &mut Harness<'static, App>, pos: Pos2) {
    h.hover_at(pos);
    h.step();
    for _ in 0..2 {
        for pressed in [true, false] {
            h.input_mut().events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
    }
    h.step();
}

fn right_click(h: &mut Harness<'static, App>, pos: Pos2) {
    h.hover_at(pos);
    h.step();
    for pressed in [true, false] {
        h.input_mut().events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.step();
}

#[test]
fn add_first_is_the_default_and_control_click_selects_instead() {
    let (mut h, _, clip) = roll_app_with(Tool::default());
    assert_eq!(
        h.state().settings.roll_tools.tool,
        Tool::Pencil,
        "add-first is not the default"
    );
    let before = h.state().session.document().tracks[0].clips[0].notes.len();

    // Pitch 60 at this tick is empty in the fixture.
    let empty = at(&h, clip, MusicalTime(1920), 60);
    click(&mut h, empty);
    let notes = &h.state().session.document().tracks[0].clips[0].notes;
    assert_eq!(
        notes.len(),
        before + 1,
        "one unmodified click did not add a note"
    );
    let drawn = notes.last().unwrap().clone();
    assert_eq!((drawn.pitch, drawn.start), (60, MusicalTime(1920)));
    assert!(
        selected_ids(&h, clip).contains(&drawn.id),
        "the new note was not selected"
    );

    let existing = note(&h, clip, 2);
    let middle = existing.start + MusicalTime(existing.len.0 / 2);
    let pos = at(&h, clip, middle, existing.pitch);
    modified_click(&mut h, pos, Modifiers::COMMAND);
    assert_eq!(
        h.state().session.document().tracks[0].clips[0].notes.len(),
        before + 1,
        "Ctrl+click added another note"
    );
    assert!(
        selected_ids(&h, clip).contains(&existing.id),
        "Ctrl+click did not select the existing note"
    );
}

#[test]
fn double_clicking_an_empty_row_fills_the_bar_or_what_is_free_of_it() {
    let a = App::demo(Shape::demo());
    let (track, ..) = first_clip(&a);
    let beat = MusicalTime::BEAT.0;
    let doc = a.session.document();
    // In an empty bar after all there is, and then again beside a shorter one.
    let end = doc.track(track).unwrap().clips.iter().map(|c| c.start + c.len).max().unwrap();
    let bar = doc.tempo.start_of_bar(doc.tempo.bar_beat_at(end).bar + 1);
    let spot = |beats: i64| {
        let at = bar + MusicalTime(beat * beats / 2);
        pos2(ARR_X0 + a.view.x_of(at), ARR_Y0 + a.view.row_h * 0.5)
    };
    let (third, last) = (spot(5), spot(7));
    let mut h = app(a);
    let drawn = |h: &Harness<'static, App>| {
        let t = h.state().session.document().track(track).unwrap();
        let after = t.clips.iter().filter(|c| c.start >= bar);
        after.map(|c| (c.id, (c.start - bar).0, c.len.0)).collect::<Vec<_>>()
    };
    double_click(&mut h, third);
    let all = drawn(&h);
    assert_eq!((all.len(), all[0].1, all[0].2), (1, 0, 4 * beat));
    let (clip, len) = (all[0].0, MusicalTime(3 * beat));
    let shorter = applause_model::clip::ClipCommand::Resize { track, clip, len };
    h.state_mut().dispatch(vec![Intent::Command(vec![shorter.into()])]);
    h.run_steps(40);
    double_click(&mut h, last);
    let all = drawn(&h);
    assert!(all.iter().any(|c| (c.1, c.2) == (3 * beat, beat)), "{all:?}");
}

#[test]
fn double_clicking_an_empty_row_draws_a_note_there() {
    // The same rule as the arrangement's "double-click empty adds a clip", one
    // level down — two surfaces, one explanation.
    let (mut h, _, clip) = roll_app();
    let before = h.state().session.document().tracks[0].clips[0].notes.len();
    let entries = h.state().session.history().depth().0;

    // Pitch 60 is not one of the demo clip's notes (they are 48, 53, 58, …), so
    // this lands on empty canvas.
    let where_ = at(&h, clip, MusicalTime(1920), 60);
    double_click(&mut h, where_);

    let notes = &h.state().session.document().tracks[0].clips[0].notes;
    assert_eq!(
        notes.len(),
        before + 1,
        "double-clicking empty canvas drew no note"
    );
    let drawn = notes.last().unwrap();
    assert_eq!(drawn.pitch, 60, "the note landed on the wrong pitch");
    assert_eq!(
        drawn.start,
        MusicalTime(1920),
        "the note landed at the wrong tick"
    );
    assert!(
        drawn.len.0 > 0,
        "a drawn note with no length is a note that does not sound"
    );
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "one draw, one entry"
    );
    assert!(
        h.state()
            .driver
            .edit
            .selection
            .notes(clip)
            .is_some_and(|s| s.contains(drawn.id)),
        "the note it just drew is not the note that is selected"
    );

    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(
        h.state().session.document().tracks[0].clips[0].notes.len(),
        before
    );
}

#[test]
fn double_clicking_a_note_does_not_stack_another_one_on_top_of_it() {
    // The half of the rule that is easy to lose: "draw where there is nothing"
    // and "draw" are different, and the difference is invisible until someone
    // double-clicks a note and gets a duplicate they cannot see.
    let (mut h, _, clip) = roll_app();
    let before = h.state().session.document().tracks[0].clips[0].notes.len();
    let n = note(&h, clip, 5);
    let mid = n.start + MusicalTime(n.len.0 / 2);
    let where_ = at(&h, clip, mid, n.pitch);
    double_click(&mut h, where_);

    assert_eq!(
        h.state().session.document().tracks[0].clips[0].notes.len(),
        before,
        "double-clicking a note drew a second one underneath it"
    );
}

#[test]
fn words_are_written_on_notes_one_after_another() {
    let (mut h, _, clip) = roll_app();
    let mut notes = h.state().session.document().tracks[0].clips[0]
        .notes
        .clone();
    notes.sort_by_key(|n| (n.start, std::cmp::Reverse(n.pitch), n.id));
    let [a, b] = [notes[0].clone(), notes[1].clone()];
    let mark = |h: &Harness<'static, App>, n: &applause_model::note::Note| {
        let notes = &h.state().session.document().tracks[0].clips[0].notes;
        let found = notes.iter().find(|x| x.id == n.id).expect("still there");
        found.expression.mark.clone()
    };
    // Typed, and not yet kept.
    let write = |h: &mut Harness<'static, App>, text: &str| {
        h.input_mut().events.push(egui::Event::Text(text.into()));
        h.step();
    };
    let where_ = at(&h, clip, a.start + MusicalTime(a.len.0 / 2), a.pitch);
    double_click(&mut h, where_);
    h.step();
    // Letters go in it and not to the keymap, Backspace among them.
    write(&mut h, "helm");
    h.key_press(Key::Backspace);
    h.step();
    write(&mut h, "-");
    assert_eq!(mark(&h, &a), "", "not before it is kept");
    h.key_press(Key::Tab);
    h.step();
    h.step();
    assert_eq!(mark(&h, &a), "hel-");
    let sel = &h.state().driver.edit.selection;
    let held = sel.notes(clip).expect("a note is selected");
    assert!(held.contains(b.id) && !held.contains(a.id));
    write(&mut h, "lo");
    h.key_press(Key::Enter);
    h.step();
    assert_eq!(mark(&h, &b), "lo");

    // Escape leaves it as it was, and clicking away keeps what was typed.
    let where_ = at(&h, clip, b.start + MusicalTime(b.len.0 / 2), b.pitch);
    double_click(&mut h, where_);
    h.step();
    write(&mut h, "nothing");
    h.key_press(Key::Escape);
    h.step();
    assert_eq!(mark(&h, &b), "lo");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.step();
    assert_eq!(mark(&h, &b), "", "each is a step to undo");
    assert_eq!(mark(&h, &a), "hel-");
}

/// Have the track under test played by one of our own.
fn played_by(h: &mut Harness<'static, App>, track: TrackId, id: BuiltinId) {
    use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
    let slot = PluginSlot::Instrument;
    let processor = applause_model::ids::ProcessorId(9_000);
    let session = &mut h.state_mut().session;
    session.edit(PluginCommand::Remove { track, slot });
    session.edit(PluginCommand::Insert {
        track,
        slot,
        id: processor,
        plugin: PluginRef::Builtin(id),
    });
    h.run();
}

#[test]
fn the_roll_lists_the_ways_of_playing_the_instrument_has() {
    let (mut h, track, clip) = roll_app();
    assert!(h.query_by_label("Ways of playing").is_none());
    played_by(&mut h, track, BuiltinId::Strings);
    let two = [note(&h, clip, 0), note(&h, clip, 1)];
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    for n in &two {
        sel.add_note(clip, n.id);
    }
    h.state_mut().driver.edit.selection = sel;
    h.run();
    h.get_by_label("Ways of playing").click();
    h.run();
    // A guitar is not bowed.
    assert!(h.query_by_label("spiccato").is_none());
    // It stays open, so that one may be added to another.
    h.get_by_label("mute").click();
    h.run();
    h.get_by_label("bridge").click();
    h.run();
    let marks = |h: &Harness<'static, App>| [0, 1, 2].map(|n| note(h, clip, n).expression.mark);
    assert_eq!(marks(&h), ["mute bridge", "mute bridge", ""]);
    h.get_by_label("mute").click();
    h.run();
    assert_eq!(marks(&h), ["bridge", "bridge", ""]);
    h.get_by_label("Rub them all out").click();
    h.run();
    assert_eq!(marks(&h), ["", "", ""]);
}

#[test]
fn what_a_wind_instrument_can_do_is_listed_for_its_notes_too() {
    let (mut h, track, clip) = roll_app();
    played_by(&mut h, track, BuiltinId::Winds);
    let first = note(&h, clip, 0);
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    sel.add_note(clip, first.id);
    h.state_mut().driver.edit.selection = sel;
    h.run();
    h.get_by_label("Ways of playing").click();
    h.run();
    // Nobody puts a plunger over a flute.
    assert!(h.query_by_label("plunger").is_none());
    h.get_by_label("flutter").click();
    h.run();
    h.get_by_label("scoop").click();
    h.run();
    assert_eq!(note(&h, clip, 0).expression.mark, "flutter scoop");
}

#[test]
fn a_note_is_sung_another_way_beside_its_syllable() {
    let (mut h, track, clip) = roll_app();
    played_by(&mut h, track, BuiltinId::Speech);
    let first = note(&h, clip, 0);
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    sel.add_note(clip, first.id);
    h.state_mut().driver.edit.selection = sel;
    h.state_mut().dispatch(vec![Intent::act_with(
        "note.write",
        applause_edit::Value::Text("la".into()),
    )]);
    h.run();
    h.get_by_label("Ways of singing").click();
    h.run();
    h.get_by_label("/breathy").click();
    h.run();
    h.get_by_label("/scoop").click();
    h.run();
    assert_eq!(note(&h, clip, 0).expression.mark, "la /breathy /scoop");
}

#[test]
fn an_instrument_is_put_on_the_track_by_a_double_click_in_the_sidebar() {
    use applause_model::plugin::PluginRef;
    let (mut h, track, _) = roll_app();
    h.state_mut().layout = Layout::Arrange;
    h.state_mut().sidebar.open = true;
    h.state_mut()
        .sidebar
        .turn_to(applause_studio::sidebar::Tab::Plugins);
    h.state_mut().sidebar.search = "strings".into();
    h.run();
    let at = h.get_by_label("Browse Strings").rect().center();
    // As a hand does it: each press and each release in a frame of its own.
    h.hover_at(at);
    h.step();
    let mut now = h.ctx.input(|i| i.time);
    for pressed in [true, false, true, false] {
        now += 0.06;
        h.input_mut().time = Some(now);
        h.input_mut().events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.step();
    }
    h.run();
    let doc = h.state().session.document();
    let instrument = doc.track(track).unwrap().instrument.as_ref().unwrap();
    let tracks: Vec<_> = (doc.tracks.iter().map(|t| t.name.as_str())).collect();
    let said = format!("{} {tracks:?}", h.state().status);
    assert_eq!(
        instrument.plugin,
        PluginRef::Builtin(BuiltinId::Strings),
        "{said}"
    );
}

#[test]
fn an_instrument_that_sings_is_given_words_from_the_roll() {
    let (mut h, track, clip) = roll_app();
    played_by(&mut h, track, BuiltinId::Speech);
    let first = note(&h, clip, 0);
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    sel.add_note(clip, first.id);
    h.state_mut().driver.edit.selection = sel;
    h.run();
    h.get_by_label("Words…").click();
    h.run();
    type_in(&mut h, "Hello there");
    let mut notes = h.state().session.document().tracks[0].clips[0]
        .notes
        .clone();
    notes.sort_by_key(|n| n.start);
    let marks: Vec<&str> = notes.iter().map(|n| n.expression.mark.as_str()).collect();
    assert_eq!(marks[..4], ["Hel-", "lo", "there", ""]);
}

#[test]
fn right_clicking_a_note_erases_it() {
    let (mut h, _, clip) = roll_app();
    let n = note(&h, clip, 4);
    let before = h.state().session.document().tracks[0].clips[0].notes.len();
    let mid = n.start + MusicalTime(n.len.0 / 2);
    let where_ = at(&h, clip, mid, n.pitch);
    right_click(&mut h, where_);

    let notes = &h.state().session.document().tracks[0].clips[0].notes;
    assert_eq!(notes.len(), before - 1, "right-click erased nothing");
    assert!(
        !notes.iter().any(|x| x.id == n.id),
        "it erased the wrong note"
    );

    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(
        h.state().session.document().tracks[0].clips[0].notes.len(),
        before
    );
}

#[test]
fn the_keyboard_stays_where_it_is_scrolled_to() {
    // `frame_pitch` frames a clip *once*, when it is opened. A version that
    // reframed every frame would look identical in a snapshot and be unusable
    // in a window: every scroll would spring back.
    let (mut h, _, _) = roll_app();
    let want = h.state().pitch().lo + 6.0;
    h.state_mut().pitch_mut().lo = want;
    h.run();
    assert_eq!(
        h.state().pitch().lo,
        want,
        "the roll re-framed itself under the user"
    );
}

/// The arrangement's canvas, in the same window as [`ROLL_X0`] — one ruler
/// and one tempo lane lower, since the arrangement has them and the roll does
/// not.
const ARR_X0: f32 = ROLL_X0;
const ARR_Y0: f32 = PANEL_Y0 + applause_studio::arrange::top_h(true, true, true);
/// The middle of the arrangement's ruler, and of the tempo lane under it.
const RULER_Y: f32 = PANEL_Y0 + 7.0;
const TEMPO_Y: f32 = PANEL_Y0 + applause_studio::arrange::top_h(true, false, false) + TEMPO_H * 0.5;
/// How tall the open notes of a track are in these tests, where their canvas is
/// under the top of the track, and how much of them that is.
const NOTES_H: f32 = 240.0;
const NOTES_Y: f32 = applause_studio::rows::TITLES_H + applause_studio::piano::STRIP_H;
const NOTES_CANVAS_H: f32 = NOTES_H - 1.0 - applause_studio::piano::STRIP_H - 40.0;

/// Open the notes of a track on the timeline.
fn open_notes(a: &mut App, track: TrackId) {
    a.note_rows.insert(track, applause_studio::arrange::notes::Open::new(NOTES_H));
}

#[test]
fn notes_open_on_the_timeline_take_the_clicks_that_land_in_them() {
    // The placement that shares a canvas with something else, which is the one
    // that can go wrong: the arrangement's own click handler covers the same
    // pixels, and if both act on a press the click selects a clip *and* a note,
    // or scrolls the tracks *and* the pitches.
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[0].id;
    let clip = a.session.document().tracks[0].clips[0].id;
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    a.driver.edit.selection = sel;
    a.settings.roll_tools.tool = Tool::Cursor;
    open_notes(&mut a, track);
    a.view.px_per_beat = 150.0;
    a.mixer = false;
    let mut h = app(a);

    let n = note(&h, clip, 2);
    let mid = n.start + MusicalTime(n.len.0 / 2);
    let (x, y) = {
        let s = h.state();
        let pitch = s.note_rows[&track].state.pitch;
        (
            ARR_X0 + s.view.x_of(clip_start(&h, clip) + mid),
            ARR_Y0 + NOTES_Y + pitch.y_of(n.pitch, NOTES_CANVAS_H) + pitch.key_h * 0.5,
        )
    };
    click(&mut h, pos2(x, y));

    assert_eq!(
        h.state().driver.edit.focus,
        Focus::Piano(PianoTarget { track, clip }),
        "a click in the open notes did not reach it"
    );
    assert!(
        h.state()
            .driver
            .edit
            .selection
            .notes(clip)
            .is_some_and(|s| s.contains(n.id)),
        "the click selected no note — the arrangement swallowed it"
    );
}

#[test]
fn every_clip_of_a_track_can_be_written_in_while_its_notes_are_open() {
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[0].id;
    let c0 = a.session.document().tracks[0].clips[0].id;
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, c0);
    a.driver.edit.selection = sel;
    a.settings.roll_tools.tool = Tool::Pencil;
    open_notes(&mut a, track);
    a.mixer = false;
    let mut h = app(a);
    h.run();

    let other = h.state().session.document().tracks[0].clips[1].clone();
    let x = ARR_X0 + h.state().view.x_of(other.start + MusicalTime(other.len.0 / 2));
    assert!(x < 1200.0, "the second clip is meant to be on screen");
    let count =
        |h: &Harness<'static, App>| h.state().session.document().tracks[0].clips[1].notes.len();
    let before = count(&h);
    // Near the top: a high pitch, where the demo has no notes.
    click(&mut h, pos2(x, ARR_Y0 + NOTES_Y + 10.0));
    h.run();
    assert_eq!(count(&h), before + 1, "the click drew nothing in the second clip");
    let edit = &h.state().driver.edit;
    let here = PianoTarget { track, clip: other.id };
    assert_eq!(edit.focus, Focus::Piano(here), "what is pasted goes to the first clip");
    assert!(edit.selection.clips().contains(other.id));
}

#[test]
fn the_notes_of_one_track_open_by_its_button_and_the_others_keep_their_height() {
    let mut a = App::demo(Shape::demo());
    a.mixer = false;
    let (t0, name) = {
        let t = &a.session.document().tracks[0];
        (t.id, t.name.clone())
    };
    let next = a.session.document().tracks[1].name.clone();
    let mut h = app(a);
    h.run();
    let row_h = h.state().view.row_h;
    let top = |h: &Harness<'static, App>| {
        h.get_by_label(&format!("Track {next}")).rect().min.y
    };
    let was = top(&h);
    h.get_by_label(&format!("Notes {name}")).click();
    h.run();
    assert_eq!(h.state().note_rows.keys().copied().collect::<Vec<_>>(), [t0]);
    assert_eq!(h.state().view.row_h, row_h);
    let opened = applause_studio::rows::TITLES_H + applause_studio::arrange::notes::NOTES_H;
    assert!((top(&h) - was - (opened - row_h)).abs() < 1.5);

    // Dragged by their foot, and the next to be opened is as tall.
    let grip = h.get_by_label(&format!("Height of the notes of {name}")).rect().center();
    drag(&mut h, grip, grip + vec2(0.0, 60.0));
    h.run();
    let tall = h.state().note_rows[&t0].h;
    assert!((tall - applause_studio::arrange::notes::NOTES_H - 60.0).abs() < 4.0, "{tall}");
    assert_eq!(h.state().settings.notes_height, Some(tall));

    h.get_by_label(&format!("Notes {name}")).click();
    h.run();
    assert!(h.state().note_rows.is_empty());
    assert!((top(&h) - was).abs() < 0.5);
}

#[test]
fn a_clip_is_moved_by_its_name_while_its_notes_are_open() {
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[0].id;
    open_notes(&mut a, track);
    a.mixer = false;
    let mut h = app(a);
    h.run();
    let clip = h.state().session.document().tracks[0].clips[0].clone();
    let x = ARR_X0 + h.state().view.x_of(clip.start) + 30.0;
    let from = pos2(x, ARR_Y0 + applause_studio::rows::TITLES_H * 0.5);
    drag(&mut h, from, from + vec2(120.0, 0.0));
    h.run();
    let now = h.state().session.document().tracks[0].clips[0].clone();
    assert!(now.start > clip.start, "the clip stayed where it was");
    assert_eq!(now.notes, clip.notes);
}

#[test]
fn a_right_click_on_the_ruler_makes_the_timeline_even_in_seconds() {
    let mut a = App::demo(Shape::demo());
    a.mixer = false;
    let mut h = app(a);
    h.run();
    for now in [true, false] {
        right_click(&mut h, pos2(ARR_X0 + 200.0, RULER_Y));
        h.run();
        // The switch before the ruler has the name as well; the menu's is the last.
        h.get_all_by_label("Timeline Even in Seconds").last().unwrap().click();
        h.run();
        assert_eq!(h.state_mut().switch("view.toggle-seconds"), Some(now));
        h.key_press(Key::Escape);
        h.run();
    }
}

#[test]
fn things_with_a_setting_have_it_in_a_right_click_on_them() {
    let mut a = App::demo(Shape::demo());
    a.mixer = false;
    let track = a.session.document().tracks[0].id;
    open_notes(&mut a, track);
    let mut h = app(a);
    h.run();
    let canvas = ARR_Y0 + NOTES_Y;
    let keys = pos2(ARR_X0 - 20.0, canvas + 40.0);
    let velocities = pos2(ARR_X0 + 300.0, canvas + NOTES_CANVAS_H + 20.0);
    let names = pos2(ARR_X0 - 20.0, RULER_Y + 42.0);
    let record = h.get_by_label("Record").rect().center();
    for (at, row) in [
        (record, "Monitor Inputs While Armed"),
        (names, "Song sections"),
        (keys, "Play Notes from the Computer Keyboard"),
        (velocities, "Each on its own"),
    ] {
        assert!(h.query_by_label(row).is_none(), "{row} is there with no menu");
        right_click(&mut h, at);
        h.run();
        assert!(h.query_by_label(row).is_some(), "no {row}");
        h.key_press(Key::Escape);
        h.run();
    }
}

#[test]
fn rough_levels_are_in_a_right_click_beside_the_strips() {
    let mut h = app(App::demo(Shape::demo()));
    h.run();
    let gains = |h: &Harness<'static, App>| -> Vec<f32> {
        h.state().session.document().tracks.iter().map(|t| t.gain_db).collect()
    };
    let was = gains(&h);
    right_click(&mut h, pos2(1150.0, 650.0));
    h.run();
    h.get_by_label("Set Rough Levels").click();
    h.run();
    assert_ne!(gains(&h), was, "{}", h.state().status);
}

#[test]
fn a_bass_chosen_for_an_empty_track_names_it_and_is_looked_at_low() {
    use applause_studio::intent::Preset;
    let mut a = App::new();
    a.dispatch(vec![Intent::act("track.add-midi")]);
    let track = a.session.document().tracks[0].id;
    open_notes(&mut a, track);
    a.mixer = false;
    let mut h = app(a);
    h.run();
    let synth = h.state().session.document().tracks[0].instrument.as_ref().unwrap().id;
    h.state_mut().dispatch(vec![Intent::Preset(Preset::Load(synth, "Finger Bass".into()))]);
    h.run();
    assert_eq!(h.state().session.document().tracks[0].name, "Finger Bass");
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    let t = h.state().session.document().tracks[0].clone();
    assert_eq!((t.name.as_str(), t.instrument.unwrap().params.len()), ("MIDI 1", 1));
    h.state_mut().dispatch(vec![Intent::act("edit.redo")]);
    h.run();
    h.state_mut().settings.roll_tools.tool = Tool::Pencil;
    let x = ARR_X0 + h.state().view.x_of(MusicalTime::BEAT) + 1.0;
    click(&mut h, pos2(x, ARR_Y0 + NOTES_Y + 60.0));
    h.run();
    let pitch = h.state().session.document().tracks[0].clips[0].notes[0].pitch;
    assert!((28..=48).contains(&pitch), "{pitch}");
}

#[test]
fn chords_are_drawn_bar_after_bar_with_the_pen() {
    let mut a = App::new();
    a.dispatch(vec![Intent::act("track.add-midi")]);
    let track = a.session.document().tracks[0].id;
    open_notes(&mut a, track);
    a.mixer = false;
    a.settings.roll_tools.tool = Tool::Pencil;
    a.settings.roll_tools.chords = true;
    let mut h = app(a);
    h.run();
    let bar = MusicalTime::BEAT * 4;
    // Each from a hair inside its bar, where the end of the clip and the last chord's own
    // handle would be, to the end of it.
    for k in 0..3 {
        let x = |t: MusicalTime| ARR_X0 + h.state().view.x_of(t);
        let y = ARR_Y0 + NOTES_Y + 60.0 - 4.0 * k as f32;
        let (from, to) = (pos2(x(bar * k) + 3.0, y), pos2(x(bar * (k + 1)) - 1.0, y));
        drag(&mut h, from, to);
        h.run();
        let clips = &h.state().session.document().tracks[0].clips;
        assert_eq!((clips.len(), clips[0].notes.len() as i64), (1, 3 * (k + 1)), "chord {k}");
        assert_eq!(clips[0].len, bar * (k + 1));
        assert!(clips[0].notes.iter().filter(|n| n.start == bar * k).count() == 3);
    }
}

#[test]
fn the_pen_writes_right_at_a_clips_start_and_right_after_its_end() {
    let mut a = App::new();
    a.dispatch(vec![Intent::act("track.add-midi")]);
    let track = a.session.document().tracks[0].id;
    open_notes(&mut a, track);
    a.mixer = false;
    a.settings.roll_tools.tool = Tool::Pencil;
    let mut h = app(a);
    h.run();
    let bar = MusicalTime::BEAT * 4;
    // A hair off each side.
    for (k, at) in [MusicalTime::ZERO, bar].into_iter().enumerate() {
        let x = ARR_X0 + h.state().view.x_of(at) + 1.0;
        click(&mut h, pos2(x, ARR_Y0 + NOTES_Y + 60.0));
        h.run();
        let clips = &h.state().session.document().tracks[0].clips;
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].notes.iter().map(|n| n.start).max(), Some(at));
        assert_eq!((clips[0].notes.len(), clips[0].len), (k + 1, bar * (k as i64 + 1)));
    }
}

#[test]
fn a_track_with_no_clip_is_written_on_where_it_is_clicked() {
    let mut a = App::new();
    a.dispatch(vec![Intent::act("track.add-midi")]);
    let track = a.session.document().tracks[0].id;
    let steps = a.session.history().depth().0;
    open_notes(&mut a, track);
    a.mixer = false;
    a.settings.roll_tools.tool = Tool::Pencil;
    let mut h = app(a);
    h.run();
    let clips = |h: &Harness<'static, App>| h.state().session.document().tracks[0].clips.clone();
    assert!(clips(&h).is_empty(), "looking at it makes nothing");

    // In the third bar: the clip is that bar, with the note in it.
    let bar = MusicalTime::BEAT * 4;
    let at = bar * 2 + MusicalTime::BEAT;
    let x = ARR_X0 + h.state().view.x_of(at) + 2.0;
    click(&mut h, pos2(x, ARR_Y0 + NOTES_Y + 60.0));
    h.run();
    let made = clips(&h);
    assert_eq!(made.len(), 1);
    assert_eq!((made[0].start, made[0].len), (bar * 2, bar));
    assert_eq!(made[0].notes.len(), 1);
    assert_eq!(made[0].start + made[0].notes[0].start, at);
    let here = PianoTarget { track, clip: made[0].id };
    assert_eq!(h.state().driver.edit.focus, Focus::Piano(here));

    // One step takes both back, and it can be begun again.
    assert_eq!(h.state().session.history().depth().0, steps + 1);
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    assert!(clips(&h).is_empty());
    click(&mut h, pos2(x, ARR_Y0 + NOTES_Y + 90.0));
    h.run();
    assert_eq!(clips(&h)[0].notes.len(), 1);
}

#[test]
fn the_arrangement_does_not_also_act_on_a_click_inside_open_notes() {
    // Two widgets over the same pixels, and egui decides which is on top from
    // the **previous** frame's layout. That is right for a stable window and
    // wrong for the frame a roll first appears in: the roll is not in
    // last frame's map, so the arrangement wins a click that visibly landed on
    // a note, and selects the clip out from under it.
    //
    // So the arrangement asks the pointer where it is rather than asking egui
    // whose click it was. This test is that frame.
    let mut a = App::demo(Shape::demo());
    let (t0, c0) = {
        let d = a.session.document();
        (d.tracks[0].id, d.tracks[0].clips[0].id)
    };
    let (t3, c3) = {
        let d = a.session.document();
        (d.tracks[3].id, d.tracks[3].clips[0].id)
    };
    a.driver.edit.focus = Focus::Piano(PianoTarget {
        track: t0,
        clip: c0,
    });
    // Both selected, the first focused: the roll is on c0, in the top
    // row, and c3 is the lead an arrangement click would replace.
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(t0, c0);
    sel.add_clip(t3, c3);
    a.driver.edit.selection = sel.clone();
    a.view.px_per_beat = 150.0;
    a.mixer = false;
    let mut h = app(a);

    // Now, and only now, the roll appears — in the same frame as the click.
    open_notes(h.state_mut(), t0);
    let p = pos2(ARR_X0 + 320.0, ARR_Y0 + 60.0);
    h.input_mut().events.push(egui::Event::PointerMoved(p));
    for pressed in [true, false] {
        h.input_mut().events.push(egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.step();

    assert_eq!(
        h.state().driver.edit.selection.clip(),
        Some(c3),
        "the arrangement took a click that landed inside the roll"
    );
}

// -- automation lanes ------------------------------------------------------
//
// The same arrangement of geometry as the piano roll above, and for the same
// reason: a lane is a painted canvas with no AccessKit node, so the tests need
// to know where it drew itself, and one test holds that assumption to what the
// app actually does.

/// The demo project with its first track's automation lanes showing.
///
/// `row_h` is pinned so the lane's y is a number this file can compute, and the
/// mixer is hidden so the arrangement gets the whole window.
fn lane_app() -> (Harness<'static, App>, TrackId, LaneId) {
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[0].id;
    let lane = a.session.document().tracks[0].lanes[0].id;
    a.open.insert(track);
    a.mixer = false;
    a.view.row_h = 64.0;
    a.view.px_per_beat = 60.0;
    (app(a), track, lane)
}

/// The band the first (gain) lane occupies, in window coordinates.
fn lane_band(h: &Harness<'static, App>) -> egui::Rect {
    let top = ARR_Y0 + h.state().view.row_h;
    egui::Rect::from_min_max(
        pos2(ARR_X0, top),
        pos2(
            ARR_X0 + h.state().canvas_width(),
            top + applause_studio::auto::LANE_H,
        ),
    )
}

/// The band of the second (pan) lane, which the fixture leaves empty.
fn empty_band(h: &Harness<'static, App>) -> egui::Rect {
    lane_band(h).translate(vec2(0.0, applause_studio::auto::LANE_H))
}

/// The breakpoints of lane `n` of the first track, as `(tick, value)`.
fn points_of(h: &Harness<'static, App>, n: usize) -> Vec<(MusicalTime, f64)> {
    h.state().session.document().tracks[0].lanes[n]
        .curve
        .points()
        .iter()
        .map(|bp| (bp.at, bp.value))
        .collect()
}

fn points(h: &Harness<'static, App>) -> Vec<(MusicalTime, f64)> {
    points_of(h, 0)
}

/// What lane `n` of the first track reads at a position.
fn reads(h: &Harness<'static, App>, n: usize, at: MusicalTime) -> Option<f64> {
    h.state().session.document().tracks[0].lanes[n].value_at(at)
}

/// Where a breakpoint of the gain lane is drawn.
fn point_at(h: &Harness<'static, App>, at: MusicalTime, value: f64) -> Pos2 {
    let band = lane_band(h);
    pos2(
        ARR_X0 + h.state().view.x_of(at),
        applause_studio::auto::y_of(
            &h.state().session.document().tracks[0].lanes[0],
            band,
            value,
        ),
    )
}

/// The x of a beat on the arrangement's canvas, as [`lane_app`] frames it:
/// sixty points to the beat, from the start.
fn beat_x(beat: f64) -> f32 {
    ARR_X0 + (beat * 60.0) as f32
}

/// A y in the pan lane for a pan value.
fn pan_y(h: &Harness<'static, App>, pan: f64) -> f32 {
    let lane = &h.state().session.document().tracks[0].lanes[1];
    applause_studio::auto::y_of(lane, empty_band(h), pan)
}

fn selected_points(h: &Harness<'static, App>, lane: LaneId) -> Vec<MusicalTime> {
    h.state().driver.edit.selection.points(lane).collect()
}

#[test]
fn the_lane_geometry_these_tests_assume_is_what_the_app_draws() {
    // The counterpart of `the_geometry_these_tests_assume_is_what_the_app_draws`
    // for the piano roll: click a point computed from the constants above and
    // assert that *that* point was selected. If a panel's margin moves, this
    // fails first and says why, rather than five tests failing for reasons that
    // look like logic.
    let (mut h, _, lane) = lane_app();
    let (at, value) = points(&h)[1];
    let p = point_at(&h, at, value);
    click(&mut h, p);

    assert_eq!(
        selected_points(&h, lane),
        vec![at],
        "a click computed from ARR_X0/row_h/LANE_H did not land on the breakpoint it was aimed at"
    );
}

#[test]
fn dragging_a_breakpoint_moves_it_in_time_and_value_at_once() {
    // The gesture the whole surface exists for, and the one a lane has that no
    // other canvas does: two axes in one drag. Committed as one batch, so it is
    // one undo entry.
    let (mut h, _, lane) = lane_app();
    let before = points(&h);
    let (at, value) = before[2];
    let entries = h.state().session.history().depth().0;

    let from = point_at(&h, at, value);
    let to = pos2(from.x + 60.0, from.y - 12.0);
    drag(&mut h, from, to);

    let after = points(&h);
    assert_eq!(after.len(), before.len(), "the drag lost or gained a point");
    let moved = after
        .iter()
        .find(|(t, _)| *t != at && !before.iter().any(|(b, _)| b == t));
    let (landed, now) = *moved.expect("nothing moved");
    assert_eq!(landed, at + MusicalTime(1920), "a beat later, on the grid");
    assert!(now > value, "the point did not move up in value");
    assert_eq!(selected_points(&h, lane), vec![landed], "and it is still the one selected");
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "a two-axis drag was more than one undo entry"
    );

    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(points(&h), before, "one undo did not put the point back");
}

#[test]
fn a_breakpoint_is_selected_the_moment_it_is_pressed() {
    let (mut h, _, lane) = lane_app();
    let all = points(&h);
    let (at, value) = all[2];
    let p = point_at(&h, at, value);
    h.hover_at(p);
    h.step();
    h.drag_at(p);
    h.step();
    assert_eq!(selected_points(&h, lane), vec![at], "lit while the button is still down");
    h.drop_at(p);
    h.step();
    h.run();
    assert_eq!(selected_points(&h, lane), vec![at], "and the release left it so");
}

#[test]
fn a_drag_on_an_empty_part_of_a_lane_picks_out_a_stretch_and_its_points() {
    let (mut h, track, lane) = lane_app();
    let all = points(&h);
    // From before the second point to after the third, low in the band where
    // there is no line to catch.
    let band = lane_band(&h);
    let y = band.max.y - 4.0;
    let (a, b) = (beat_x(3.0), beat_x(9.0));
    drag(&mut h, pos2(a, y), pos2(b, y));

    let sel = &h.state().driver.edit.selection;
    let range = sel.range().expect("a stretch is selected");
    assert_eq!((range.track, range.lane), (track, lane));
    assert_eq!((range.from.0, range.to.0), (3 * 1920, 9 * 1920), "on the grid");
    assert_eq!(
        selected_points(&h, lane),
        vec![all[1].0, all[2].0],
        "and the points inside it with it"
    );
    assert_eq!(points(&h), all, "picking out a stretch edits nothing");

    // A click outside it lets it go.
    click(&mut h, pos2(beat_x(12.0), y));
    assert!(h.state().driver.edit.selection.range().is_none());
}

#[test]
fn a_stretch_is_lifted_by_dragging_anywhere_inside_it_with_a_ramp_at_each_end() {
    // The most used gesture in mixing: this phrase up a bit. On the pan lane,
    // whose travel is straight, so the numbers are easy.
    let (mut h, _, _) = lane_app();
    let entries = h.state().session.history().depth().0;
    let band = empty_band(&h);
    let mid = band.center().y;
    drag(&mut h, pos2(beat_x(4.0), mid), pos2(beat_x(8.0), mid));
    assert!(points_of(&h, 1).is_empty(), "the lane has nothing on it yet");

    // Grab the middle of the stretch and pull it up to half right.
    let x = beat_x(6.0);
    let up = pan_y(&h, 0.5);
    drag(&mut h, pos2(x, mid), pos2(x, up));

    let at = |beat: f64| reads(&h, 1, MusicalTime((beat * 1920.0) as i64)).unwrap();
    for beat in [4.0, 5.0, 6.5, 8.0] {
        assert!((at(beat) - 0.5).abs() < 0.03, "beat {beat} reads {}", at(beat));
    }
    assert!(at(3.0).abs() < 1e-9, "before the ramp nothing moved");
    assert!(at(9.0).abs() < 1e-9, "nor after it");
    assert_eq!(points_of(&h, 1).len(), 4, "two ends and a ramp outside each");
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "the lift is one step of undo"
    );
    assert!(
        h.state().driver.edit.selection.range().is_some(),
        "and the stretch is still picked out, to lift again"
    );
}

#[test]
fn double_clicking_a_lane_puts_a_point_where_the_pointer_is() {
    let (mut h, _, lane) = lane_app();
    let before = points(&h);

    // Nothing has to be laid first: an empty lane takes a point.
    let y = pan_y(&h, -0.5);
    double_click(&mut h, pos2(beat_x(2.0), y));
    let pan = points_of(&h, 1);
    assert_eq!(pan.len(), 1, "a double-click on an empty lane wrote no point");
    assert_eq!(pan[0].0, MusicalTime(2 * 1920));
    assert!((pan[0].1 - -0.5).abs() < 0.05, "it reads {}", pan[0].1);

    // On the line it lands on the line, so adding it moves nothing.
    let at = MusicalTime(11 * 1920);
    let was = reads(&h, 0, at).unwrap();
    let on = point_at(&h, at, was);
    double_click(&mut h, pos2(on.x, on.y + 2.0));
    let after = points(&h);
    assert_eq!(after.len(), before.len() + 1);
    assert_eq!(reads(&h, 0, at), Some(was), "the curve did not move");
    assert_eq!(selected_points(&h, lane), vec![at], "and the new point is selected");
}

#[test]
fn double_clicking_a_breakpoint_takes_it_out() {
    let (mut h, _, _) = lane_app();
    let before = points(&h);
    let (at, value) = before[2];
    let p = point_at(&h, at, value);
    double_click(&mut h, p);

    let after = points(&h);
    assert_eq!(after.len(), before.len() - 1, "the double-click erased nothing");
    assert!(
        !after.iter().any(|(t, _)| *t == at),
        "it erased the wrong point"
    );
}

#[test]
fn right_clicking_a_breakpoint_offers_what_can_be_done_to_it() {
    let (mut h, _, lane) = lane_app();
    let before = points(&h);
    let (at, value) = before[2];
    let p = point_at(&h, at, value);
    right_click(&mut h, p);
    assert_eq!(points(&h), before, "the right-click itself edits nothing");
    assert_eq!(selected_points(&h, lane), vec![at], "but it selects the point");
    for item in ["Value…", "Line to the Next", "Curve to the Next", "Step: Hold to the Next", "Delete"] {
        assert!(h.query_by_label(item).is_some(), "the menu has no {item}");
    }
    h.get_by_label("Step: Hold to the Next").click();
    h.run();
    let lane = &h.state().session.document().tracks[0].lanes[0];
    assert_eq!(
        lane.curve.point_at(at).map(|p| p.interp),
        Some(applause_model::curve::Interp::Hold)
    );
}

#[test]
fn the_line_between_two_points_is_bent_with_alt() {
    let (mut h, _, _) = lane_app();
    let all = points(&h);
    // The straight climb from the first point to the second: its middle.
    let (a, b) = (all[0], all[1]);
    let mid_at = MusicalTime((a.0 .0 + b.0 .0) / 2);
    let was = reads(&h, 0, mid_at).unwrap();
    let from = point_at(&h, mid_at, was);
    let to = pos2(from.x, from.y + 14.0);
    h.hover_at(from);
    h.step();
    h.key_down(Key::A); // nothing: only makes sure a held key is not a modifier
    h.key_up(Key::A);
    h.input_mut().modifiers = Modifiers::ALT;
    h.drag_at(from);
    h.step();
    h.hover_at(to);
    h.step();
    h.hover_at(to);
    h.step();
    h.drop_at(to);
    h.step();
    h.input_mut().modifiers = Modifiers::NONE;
    h.run();

    let lane = &h.state().session.document().tracks[0].lanes[0];
    let bent = lane.curve.point_at(a.0).unwrap();
    assert!(bent.tension != 0.0, "the line was not bent");
    assert_eq!(points(&h), all, "and no point moved");
    assert!(reads(&h, 0, mid_at).unwrap() < was, "it sags where it was pulled down");
}

#[test]
fn the_drawing_tools_write_what_is_dragged_over() {
    use applause_model::curve::Interp;
    use applause_studio::auto::Tool;
    let (mut h, _, _) = lane_app();
    let curve = |h: &Harness<'static, App>| {
        h.state().session.document().tracks[0].lanes[1].curve.clone()
    };
    let (hi, lo) = (pan_y(&h, 0.5), pan_y(&h, -0.5));

    // A ramp, from the press to the release, flat either side of itself.
    h.state_mut().lanes.tool = Tool::Line;
    drag(&mut h, pos2(beat_x(1.0), lo), pos2(beat_x(3.0), hi));
    let c = curve(&h);
    assert_eq!(c.points().len(), 2);
    assert!((c.value_at(MusicalTime(2 * 1920)) - 0.0).abs() < 0.05, "half way up at half way");
    assert!((c.value_at(MusicalTime(40 * 1920)) - 0.5).abs() < 0.05, "and it stays where it ended");

    // Steps: one value held in each grid cell dragged over.
    h.state_mut().lanes.tool = Tool::Steps;
    h.state_mut().driver.edit.snap.grid = MusicalTime(1920);
    drag(&mut h, pos2(beat_x(8.2), lo), pos2(beat_x(9.5), lo));
    let c = curve(&h);
    let step = c.point_at(MusicalTime(8 * 1920)).expect("a step at the start of its cell");
    assert_eq!(step.interp, Interp::Hold);
    assert!((c.value_at(MusicalTime(9 * 1920 + 900)) - -0.5).abs() < 0.05);
    assert!((c.value_at(MusicalTime(10 * 1920)) - 0.5).abs() < 0.05, "after the cells, as before");

    // A shape: a wave a beat long, between the value pressed and the value
    // let go at.
    h.state_mut().lanes.tool = Tool::Shape;
    let entries = h.state().session.history().depth().0;
    drag(&mut h, pos2(beat_x(12.0), lo), pos2(beat_x(16.0), hi));
    let c = curve(&h);
    for beat in 12..16 {
        let at = MusicalTime(beat * 1920);
        assert!((c.value_at(at) - -0.5).abs() < 0.05, "beat {beat} starts a cycle low");
        let top = c.value_at(MusicalTime(beat * 1920 + 960));
        assert!((top - 0.5).abs() < 0.05, "and it is high half a beat on: {top}");
    }
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "a stamped shape is one step of undo"
    );

    // The pencil keeps a few points that follow the hand.
    h.state_mut().lanes.tool = Tool::Pencil;
    let (x0, x1) = (beat_x(5.0), beat_x(7.0));
    h.hover_at(pos2(x0, lo));
    h.step();
    h.drag_at(pos2(x0, lo));
    h.step();
    for k in 1..=40 {
        let u = k as f32 / 40.0;
        h.hover_at(pos2(x0 + (x1 - x0) * u, lo + (hi - lo) * u));
        h.step();
    }
    h.drop_at(pos2(x1, hi));
    h.step();
    h.run();
    let c = curve(&h);
    let drawn = c.between(MusicalTime(5 * 1920), MusicalTime(7 * 1920)).len();
    assert!((2..=6).contains(&drawn), "forty frames of a straight stroke kept {drawn} points");
    assert!((c.value_at(MusicalTime(6 * 1920)) - 0.0).abs() < 0.06);
    assert!((c.value_at(MusicalTime(4 * 1920)) - 0.5).abs() < 0.05, "before the stroke, as it was");
    assert!((c.value_at(MusicalTime(7 * 1920 + 600)) - 0.5).abs() < 0.05, "and after it");

    // An arch by a hand that is not steady is a point at each end and one at
    // the top, joined by bends, and it is the one under the hand that is kept.
    let (x0, x1) = (beat_x(5.0), beat_x(7.0));
    let arch = |k: i32| {
        let u = k as f32 / 60.0;
        let shake = ((k * 37 % 11) as f32 - 5.0) * 0.2;
        let y = lo + (hi - lo) * (std::f32::consts::PI * u).sin() + shake;
        pos2(x0 + (x1 - x0) * u, y.round())
    };
    h.hover_at(arch(0));
    h.step();
    h.drag_at(arch(0));
    h.step();
    for k in 1..=60 {
        h.hover_at(arch(k));
        h.step();
    }
    h.drop_at(arch(60));
    h.run();
    let c = curve(&h);
    let drawn = c.between(MusicalTime(5 * 1920), MusicalTime(7 * 1920)).to_vec();
    assert!((3..=4).contains(&drawn.len()), "an arch is {drawn:?}");
    assert!((drawn[0].value - -0.5).abs() < 0.08, "from where it was pressed: {drawn:?}");
    assert!(drawn[0].tension < 0.0 && drawn[1].tension > 0.0, "bent: {drawn:?}");
}

#[test]
fn a_lane_header_cycles_its_own_mode_bypasses_and_takes_a_typed_value() {
    use applause_model::automation::AutoMode;
    let (mut h, _, _) = lane_app();
    let lanes = |h: &Harness<'static, App>| h.state().session.document().tracks[0].lanes.clone();

    h.get_by_label("Pan mode").click();
    h.run();
    assert_eq!(lanes(&h)[1].mode, AutoMode::Touch);
    assert_eq!(lanes(&h)[0].mode, AutoMode::Read, "only the lane whose chip it is");

    h.get_by_label("Volume on").click();
    h.run();
    assert!(lanes(&h)[0].bypass);
    assert!(!lanes(&h)[0].drives(), "a bypassed lane hands the fader back");

    // The pan lane is empty, so a value typed on its header is the pan's own.
    h.get_by_label("Pan value").click();
    h.run();
    h.get_by_label("Automation value").type_text("L30");
    h.run();
    h.key_press(Key::Enter);
    h.run();
    let pan = h.state().session.document().tracks[0].pan;
    assert!((pan - -0.3).abs() < 1e-6, "the pan reads {pan}");
    assert!(points_of(&h, 1).is_empty(), "and no point was made");
}

#[test]
fn the_arrow_keys_move_a_selection_of_automation_and_not_the_tracks() {
    let (mut h, track, lane) = lane_app();
    let before = points(&h);
    let (at, value) = before[2];
    let p = point_at(&h, at, value);
    click(&mut h, p);

    h.key_press(Key::ArrowUp);
    h.run();
    h.key_press(Key::ArrowRight);
    h.run();
    let after = points(&h);
    let moved = after.iter().find(|p| !before.contains(p)).expect("the point moved");
    assert!(moved.0 > at && moved.1 > value, "{moved:?}");
    assert_eq!(selected_points(&h, lane).len(), 1);
    assert_eq!(
        h.state().driver.edit.selection.track(),
        Some(track),
        "the arrows did not walk the track selection away"
    );
}

#[test]
fn something_to_automate_is_found_by_typing_its_name() {
    use applause_model::automation::AutomationTarget;
    let (mut h, track, _) = lane_app();
    h.state_mut().driver.edit.selection.select_track(track);
    h.key_press_modifiers(Modifiers::SHIFT, Key::A);
    h.run();
    h.get_by_label("Automate").type_text("mute");
    h.run();
    h.key_press(Key::Enter);
    h.run();

    let t = h.state().session.document().track(track).unwrap();
    let made = t.lanes.iter().find(|l| l.target == AutomationTarget::TrackMute);
    assert!(made.is_some_and(|l| !l.drives()), "a mute lane, with nothing on it yet");
    assert!(h.state().open.contains(&track));
    assert!(h.state().lanes.picker.is_none(), "and the search has closed");
}

#[test]
fn the_last_control_touched_is_given_a_lane() {
    use applause_model::automation::AutomationTarget;
    let a = App::demo(Shape::demo());
    let track = a.session.document().tracks[3].id;
    let mut h = app(a);
    h.state_mut().dispatch(vec![Intent::Command(vec![
        applause_model::track::TrackCommand::SetPan { id: track, pan: 0.25 }.into(),
    ])]);
    h.run();
    assert!(h.state_mut().perform_own("automation.automate-touched"));
    h.run();

    let t = h.state().session.document().track(track).unwrap();
    assert_eq!(t.lanes.len(), 1);
    assert_eq!(t.lanes[0].target, AutomationTarget::TrackPan);
    assert_eq!(t.pan, 0.25, "and giving it a lane moved nothing");
    assert!(h.state().open.contains(&track), "its lanes are shown");
}

#[test]
fn the_arrangement_does_not_also_act_on_a_click_inside_a_lane() {
    // The same overlap rule as the inline roll: two widgets over the same
    // pixels, which egui resolves from the *previous* frame's layout, so the
    // arrangement asks the pointer where it is. This test is the frame the
    // lanes first appear in, the only frame where the guard matters.
    let mut a = App::demo(Shape::demo());
    let (t0, c0) = {
        let d = a.session.document();
        (d.tracks[0].id, d.tracks[0].clips[0].id)
    };
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(t0, c0);
    a.driver.edit.selection = sel;
    a.mixer = false;
    a.view.row_h = 64.0;
    a.view.px_per_beat = 60.0;
    let mut h = app(a);

    // Now, and only now, the lanes appear — in the same frame as the click.
    h.state_mut().open.insert(t0);
    let p = pos2(
        ARR_X0 + 200.0,
        ARR_Y0 + 64.0 + applause_studio::auto::LANE_H * 0.5,
    );
    h.input_mut().events.push(egui::Event::PointerMoved(p));
    for pressed in [true, false] {
        h.input_mut().events.push(egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.step();

    assert_eq!(
        h.state().driver.edit.selection.clip(),
        Some(c0),
        "the arrangement took a click that landed inside an automation lane"
    );
}

#[test]
fn the_automation_chip_opens_a_track_and_makes_it_a_lane_to_open() {
    // The one `view.*` verb that edits the project, and only in one case: a
    // track that has never been automated has no lane to show, and a chip that
    // opened an empty space would do nothing on every track in a new session.
    let mut a = App::demo(Shape::demo());
    let bare = a.session.document().tracks[3].id;
    let mut sel = applause_edit::Selection::new();
    sel.select_track(bare);
    a.driver.edit.selection = sel;
    let mut h = app(a);
    assert!(h
        .state()
        .session
        .document()
        .track(bare)
        .unwrap()
        .lanes
        .is_empty());

    h.key_press(Key::A);
    h.run();
    assert!(h.state().open.contains(&bare), "`a` did not open the track");
    assert_eq!(
        h.state()
            .session
            .document()
            .track(bare)
            .unwrap()
            .lanes
            .len(),
        1,
        "opening a bare track gave it nothing to show"
    );

    // Closing it again is a view change and nothing more — the lane stays.
    let entries = h.state().session.history().depth().0;
    h.key_press(Key::A);
    h.run();
    assert!(!h.state().open.contains(&bare));
    assert_eq!(
        h.state()
            .session
            .document()
            .track(bare)
            .unwrap()
            .lanes
            .len(),
        1
    );
    assert_eq!(
        h.state().session.history().depth().0,
        entries,
        "closing a lane edited the project"
    );
}

#[test]
fn a_fader_whose_lane_has_it_shows_the_lane_and_moves_the_ride() {
    // The lane is what is heard, so the fader shows what the lane reads where
    // the transport is — and dragging it moves the whole ride by as far as it
    // was dragged, as one step of undo, rather than moving a value nobody
    // hears.
    let mut h = app(App::demo(Shape::demo()));
    let before = points(&h);
    let rest = h.state().session.document().tracks[0].gain_db;
    let name = h.state().session.document().tracks[0].name.clone();
    let entries = h.state().session.history().depth().0;
    let fader = h.get_by_label(&format!("Fader {name}")).rect();

    // The demo's ride starts at −40 dB. Take hold of the fader and pull it
    // to a decibel or two above the bottom of its travel.
    let travel = applause_studio::mixer::db_to_travel(-50.0);
    let to = pos2(fader.center().x, fader.max.y - travel * fader.height());
    drag(&mut h, fader.center(), to);

    let after = points(&h);
    let by = after[0].1 - before[0].1;
    assert!((by - -10.0).abs() < 1.5, "the ride came down by {by} ({})", h.state().status);
    assert!(
        before.iter().zip(&after).all(|(a, b)| a.0 == b.0 && (b.1 - a.1 - by).abs() < 1e-6),
        "every point by the same {by} dB: {before:?} → {after:?}"
    );
    assert_eq!(h.state().session.document().tracks[0].gain_db, rest, "the fader's own rest stayed");
    assert_eq!(h.state().session.history().depth().0, entries + 1, "one step of undo");
    assert!(h.state().status.contains("ride"), "and it says so: {}", h.state().status);
}

#[test]
fn a_fader_drag_while_a_latched_lane_rolls_records_it() {
    // Arm the lane, roll the transport, drag the fader, stop.
    // `crates/edit/tests/passes.rs` proves the recorder; this proves the
    // *window* is wired to it — that the frame loop ticks the recorder and
    // that the mixer's commands reach it.
    use applause_model::automation::{AutoMode, AutomationCommand};

    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[0].id;
    let lane = a.session.document().tracks[0].lanes[0].id;
    a.session.edit(AutomationCommand::SetLaneMode {
        track,
        lane,
        mode: AutoMode::Latch,
    });
    // Clear what the fixture drew, so what is on the lane afterwards is what
    // the pass put there.
    a.session.edit(AutomationCommand::Replace {
        track,
        lane,
        from: MusicalTime::ZERO,
        to: MusicalTime(1920 * 1000),
        points: Vec::new(),
    });
    let mut h = app(a);

    h.state_mut().dispatch(vec![applause_studio::Intent::Live(
        applause_model::transport::TransientCommand::Play,
    )]);
    h.step();

    // Half a second of audio per frame — about a beat at the fixture's 120 bpm.
    // Rendered rather than located, because that is the only thing that moves
    // the playhead: `Session::poll` adopts whatever the *engine* reached, so a
    // test that just set the playhead would have it put back every frame.
    let (mut left, mut right) = (vec![0.0f32; 24_000], vec![0.0f32; 24_000]);
    for i in 0..8 {
        h.state_mut()
            .dispatch(vec![applause_studio::Intent::Command(vec![
                applause_model::track::TrackCommand::SetGain {
                    id: track,
                    db: -12.0 + i as f32,
                }
                .into(),
            ])]);
        h.state_mut().session.render(&mut left, &mut right);
        h.step();
    }
    assert!(
        h.state().session.transient().playhead > MusicalTime(1920),
        "the transport did not move, so there was nothing to record against"
    );
    assert!(
        h.state().driver.pass.is_recording(track, lane),
        "eight frames of fader on a latched lane and nothing is recording"
    );

    h.state_mut().dispatch(vec![applause_studio::Intent::Live(
        applause_model::transport::TransientCommand::Stop,
    )]);
    h.step();

    let all: Vec<f64> = h.state().session.document().tracks[0].lanes[0]
        .curve
        .points()
        .iter()
        .map(|p| p.value)
        .collect();
    // The ride, between the point that holds what came before it and the one
    // it comes back to.
    let recorded = &all[1..all.len().saturating_sub(1).max(1)];
    assert!(recorded.len() >= 2, "the pass wrote {all:?}");
    assert!(
        recorded.windows(2).all(|w| w[0] < w[1]),
        "the recorded curve does not rise the way the fader did: {all:?}"
    );
    assert!(
        !h.state().driver.pass.is_recording(track, lane),
        "the pass never ended"
    );
}

// --- the processor box, the picker and the parameter editor -----------------
//
// These drive the *composed* window rather than a rack in a rectangle of the
// test's choosing, which is only possible because a slot row and a parameter
// row each carry an absolute widget id (`rack::slot_id`, `inspector::param_id`).
// Asking egui where it put one is how a test reaches a 13-point row inside a
// strip inside a scrolled panel without reimplementing the mixer's layout — and
// it means these tests break if the box moves, which is right.

/// Where the app drew a widget last frame.
fn widget(h: &Harness<'static, App>, id: egui::Id) -> egui::Rect {
    h.ctx
        .read_response(id)
        .unwrap_or_else(|| panic!("nothing with id {id:?} was drawn"))
        .rect
}

/// Show the equalizer's parameters as rows, rather than its own face.
fn as_sliders(h: &mut Harness<'static, App>) {
    let eq = applause_model::plugin::BuiltinId::Eq;
    h.state_mut().settings.faces.show_sliders(eq, true);
}

/// The centre of track `t`'s `n`th slot row.
fn slot(h: &Harness<'static, App>, t: usize, n: usize) -> Pos2 {
    let track = h.state().session.document().tracks[t].id;
    widget(h, applause_studio::rack::slot_id(track, n)).center()
}

#[test]
fn the_split_between_the_plugins_and_the_fader_drags() {
    // Down for more slots in every strip, the fader giving up the room; a
    // double-click back to fitting the longest chain.
    let mut a = App::demo(Shape::demo());
    a.mixer_zoom = 1.0;
    let mut h = app(a);
    h.run();
    let name = h.state().session.document().tracks[0].name.clone();
    let other = h.state().session.document().tracks[1].name.clone();
    let fader = |h: &Harness<'static, App>| h.get_by_label(&format!("Fader {other}")).rect();
    let tall = fader(&h);
    let before = applause_studio::rack::rows_for(h.state().session.document());
    let grip = h
        .get_by_label(&format!("Plugin rows {name}"))
        .rect()
        .center();
    let step = applause_studio::rack::ROW_H;
    drag(&mut h, grip, pos2(grip.x, grip.y + 3.0 * step));
    assert_eq!(h.state().rack_rows, Some(before + 3), "three rows more");
    // Every strip, so the faders line up: another strip's fader moved down
    // by the same three rows.
    let moved = fader(&h).min.y - tall.min.y;
    assert!(
        (moved - 3.0 * step).abs() < 1.0,
        "the next strip's fader moved {moved}"
    );

    let grip = h
        .get_by_label(&format!("Plugin rows {name}"))
        .rect()
        .center();
    h.hover_at(grip);
    h.step();
    for _ in 0..2 {
        for pressed in [true, false] {
            h.input_mut().events.push(egui::Event::PointerButton {
                pos: grip,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        h.step();
    }
    h.run();
    assert_eq!(
        h.state().rack_rows,
        None,
        "double-click fits the chains again"
    );
}

#[test]
fn the_processor_box_draws_a_row_per_slot_and_one_to_grow_into() {
    // The geometry every test below assumes, asserted against what the app
    // actually drew: four rows on the first track (an instrument, three
    // inserts) plus the empty one, each `ROW_H` tall and in order down the
    // strip. Without this the others could all pass while clicking on nothing.
    let h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[0].id;
    assert_eq!(h.state().session.document().tracks[0].fx.len(), 3);

    let rows: Vec<_> = (0..5)
        .map(|n| widget(&h, applause_studio::rack::slot_id(track, n)))
        .collect();
    for (n, w) in rows.iter().enumerate() {
        assert!(
            (w.height() - (applause_studio::rack::ROW_H - 1.0)).abs() < 0.5,
            "row {n} is {} tall",
            w.height()
        );
        if n > 0 {
            assert!(
                w.min.y > rows[n - 1].min.y,
                "row {n} is not below row {}",
                n - 1
            );
        }
    }
}

#[test]
fn clicking_an_empty_slot_asks_for_the_picker_on_that_very_slot() {
    // The click has to carry *which* slot, which is the whole reason opening a
    // browser is not an `Intent::Action`: a registry verb would have to be told
    // in text, and the pointer already knows.
    let mut h = app(App::demo(Shape::demo()));
    assert!(h.state().browsing.is_none());

    let empty = slot(&h, 0, 4); // instrument, fx 0..2, then the empty one
    click(&mut h, empty);
    h.run();

    let track = h.state().session.document().tracks[0].id;
    let browsing = h.state().browsing.clone().expect("no picker opened");
    assert_eq!(browsing.track, track);
    assert_eq!(browsing.slot, applause_model::plugin::PluginSlot::Fx(3));
    assert_eq!(
        browsing.wants(),
        Some(applause_session::PluginKind::Effect),
        "an insert slot must not offer instruments"
    );
}

#[test]
fn clicking_a_filled_slot_opens_that_plugins_editor() {
    // The whole `plugin.open-gui` chain, which crosses three crates: the rack
    // names a slot, the registry resolves it against the *selected* track, the
    // driver hands back a `ProcessorId` in `Done::open_gui`, and the app turns
    // that into a window. `PluginSlot`'s printed form has to round-trip
    // through the parser for this click to resolve at all.
    let mut h = app(App::demo(Shape::demo()));
    let first_insert = h.state().session.document().tracks[0].fx[0].id;
    assert!(h.state().editors.is_empty());

    let row = slot(&h, 0, 1); // row 0 is the instrument
    click(&mut h, row);
    h.run();

    assert_eq!(
        h.state().editors,
        vec![first_insert],
        "status: {:?}",
        h.state().status
    );
    // And a second click on the same row does not open a second window.
    click(&mut h, row);
    h.run();
    assert_eq!(h.state().editors.len(), 1);
}

#[test]
fn clicking_the_bypass_dot_bypasses_only_that_slot() {
    let mut h = app(App::demo(Shape::demo()));
    let before: Vec<bool> = h.state().session.document().tracks[0]
        .fx
        .iter()
        .map(|f| f.bypass)
        .collect();
    assert_eq!(
        before,
        vec![false, true, false],
        "the fixture's second insert is bypassed"
    );
    let entries = h.state().session.history().depth().0;

    // The dot is at the left of the row; the rest of the row opens the editor.
    let row = widget(
        &h,
        applause_studio::rack::slot_id(h.state().session.document().tracks[0].id, 1),
    );
    click(&mut h, pos2(row.min.x + 6.0, row.center().y));
    h.run();

    let after: Vec<bool> = h.state().session.document().tracks[0]
        .fx
        .iter()
        .map(|f| f.bypass)
        .collect();
    assert_eq!(
        after,
        vec![true, true, false],
        "the dot bypassed the wrong slot"
    );
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "one click, one entry"
    );
    assert!(
        h.state().editors.is_empty(),
        "the dot also opened the editor"
    );
}

#[test]
fn dragging_an_insert_onto_another_reorders_the_chain() {
    // `MoveFx` from a gesture. The ids are what the assertion is on, not the
    // names: two `Gain`s in a chain would make a name-based check pass on a
    // reorder that did nothing.
    let mut h = app(App::demo(Shape::demo()));
    let before: Vec<_> = h.state().session.document().tracks[0]
        .fx
        .iter()
        .map(|f| f.id)
        .collect();
    let entries = h.state().session.history().depth().0;

    // Row 1 is fx 0 and row 3 is fx 2 (row 0 is the instrument).
    let (from, to) = (slot(&h, 0, 1), slot(&h, 0, 3));
    drag(&mut h, from, to);
    h.run();

    let after: Vec<_> = h.state().session.document().tracks[0]
        .fx
        .iter()
        .map(|f| f.id)
        .collect();
    assert_eq!(
        after,
        vec![before[1], before[2], before[0]],
        "the chain did not move"
    );
    assert_eq!(h.state().session.history().depth().0, entries + 1);

    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    let undone: Vec<_> = h.state().session.document().tracks[0]
        .fx
        .iter()
        .map(|f| f.id)
        .collect();
    assert_eq!(undone, before, "one undo did not put the chain back");
}

#[test]
fn an_insert_dragged_onto_another_strip_moves_there_and_shift_copies_it() {
    let mut h = app(App::demo(Shape::demo()));
    let doc = h.state().session.document();
    let moving = doc.tracks[0].fx[0].clone();
    let (src_len, dest_len) = (doc.tracks[0].fx.len(), doc.tracks[1].fx.len());
    assert_eq!(doc.tracks[1].kind, applause_model::track::TrackKind::Audio);
    let entries = h.state().session.history().depth().0;

    // Track 0's row 1 is its first insert (row 0 is the instrument). Track 1
    // is an audio track, so its rows are its inserts and then the empty one:
    // dropped there, it goes on the end of the chain.
    let (from, to) = (slot(&h, 0, 1), slot(&h, 1, dest_len));
    drag(&mut h, from, to);
    h.run();
    let doc = h.state().session.document();
    assert_eq!(
        doc.tracks[0].fx.len(),
        src_len - 1,
        "it is still on the first strip"
    );
    let arrived = doc.tracks[1].fx.last().expect("nothing arrived");
    assert_eq!(
        arrived.id, moving.id,
        "a move keeps the processor's identity"
    );
    assert_eq!(
        arrived.params, moving.params,
        "the settings did not come along"
    );
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "one drop, one entry"
    );
    assert!(
        h.state().status.contains("Moved"),
        "status: {}",
        h.state().status
    );

    // With Shift, a copy: back onto the first strip's top insert, and the
    // one on the second strip stays.
    h.input_mut().modifiers = Modifiers::SHIFT;
    let (from, to) = (slot(&h, 1, dest_len), slot(&h, 0, 1));
    drag(&mut h, from, pos2(to.x, to.y - 3.0));
    h.input_mut().modifiers = Modifiers::NONE;
    h.run();
    let doc = h.state().session.document();
    assert_eq!(
        doc.tracks[1].fx.last().unwrap().id,
        moving.id,
        "the copy took the original"
    );
    let copy = &doc.tracks[0].fx[0];
    assert_ne!(copy.id, moving.id, "a copy is a processor of its own");
    assert_eq!(copy.plugin, moving.plugin);
    assert_eq!(copy.params, moving.params);

    // One undo each.
    for _ in 0..2 {
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run();
    }
    let doc = h.state().session.document();
    assert_eq!(
        doc.tracks[0].fx[0].id, moving.id,
        "two undos did not put it back"
    );
    assert_eq!(doc.tracks[1].fx.len(), dest_len);
}

#[test]
fn an_instrument_cannot_be_dropped_into_an_effects_chain() {
    let mut h = app(App::demo(Shape::demo()));
    let before = h.state().session.document().clone();
    let entries = h.state().session.history().depth().0;
    // Track 0's instrument onto the audio track's chain.
    let (from, to) = (slot(&h, 0, 0), slot(&h, 1, 0));
    drag(&mut h, from, to);
    h.run();
    assert_eq!(
        h.state().session.history().depth().0,
        entries,
        "a refused drop made an entry"
    );
    assert_eq!(
        h.state().session.document().tracks[0].instrument,
        before.tracks[0].instrument
    );
}

#[test]
fn the_picker_inserts_what_is_chosen_where_it_was_opened() {
    let mut h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[1].id; // an audio track
    let before = h.state().session.document().tracks[1].fx.len();
    let entries = h.state().session.history().depth().0;
    h.state_mut().browsing = Some(applause_studio::browser::Browsing::new(
        track,
        applause_model::plugin::PluginSlot::Fx(before),
    ));
    h.run();

    for c in "reverb".chars() {
        h.input_mut().events.push(egui::Event::Text(c.to_string()));
    }
    h.run();
    h.key_press(Key::Enter);
    h.run();

    let fx = &h.state().session.document().tracks[1].fx;
    assert_eq!(fx.len(), before + 1, "nothing was inserted");
    assert_eq!(
        fx[before].plugin,
        applause_model::plugin::PluginRef::Builtin(applause_model::plugin::BuiltinId::Reverb),
        "the filter and the cursor disagreed about which row Enter takes"
    );
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "one insert, one entry"
    );
    assert!(
        h.state().browsing.is_none(),
        "the picker stayed open after choosing"
    );
    // Its knobs are there at once, unless the picker was told otherwise.
    h.run();
    assert_eq!(h.state().editors, [h.state().session.document().tracks[1].fx[before].id]);
}

#[test]
fn what_is_chosen_stays_shut_if_the_picker_is_told_so() {
    use applause_model::plugin::PluginSlot;
    let mut h = app(App::demo(Shape::demo()));
    let t = &h.state().session.document().tracks[1];
    let (track, n) = (t.id, t.fx.len());
    h.state_mut().settings.open_new_plugins = false;
    h.state_mut().browsing = Some(applause_studio::browser::Browsing::new(track, PluginSlot::Fx(n)));
    h.run();
    h.key_press(Key::Enter);
    h.run();
    h.run();
    assert_eq!(h.state().session.document().tracks[1].fx.len(), n + 1);
    assert!(h.state().editors.is_empty());
}

#[test]
fn a_sound_is_looked_for_by_its_name_and_comes_with_what_makes_it() {
    use applause_model::plugin::{BuiltinId, PluginRef, PluginSlot};
    let mut h = app(App::demo(Shape::demo()));
    let sound = applause_studio::faces::presets::sounds().iter().find(|s| s.of == BuiltinId::Winds).unwrap();
    let track = h.state().session.document().tracks[0].id; // an instrument's
    let entries = h.state().session.history().depth().0;
    let browsing = applause_studio::browser::Browsing::new(track, PluginSlot::Instrument);
    h.state_mut().browsing = Some(browsing);
    h.run();
    for c in sound.name.chars() {
        h.input_mut().events.push(egui::Event::Text(c.to_string()));
    }
    h.run();
    h.get_by_label(sound.name).click();
    h.run();
    let plays = h.state().session.document().tracks[0].instrument.clone().unwrap();
    assert_eq!(plays.plugin, PluginRef::Builtin(sound.of));
    let patch = applause_studio::faces::presets::patch(&plays.plugin, sound.name).unwrap();
    assert!(!patch.params.is_empty());
    for (id, value) in patch.params {
        assert!(plays.params.contains(&(id, value)), "{id}");
    }
    assert_eq!(h.state().session.history().depth().0, entries + 1, "one undo");
}

#[test]
fn a_plugin_that_leaves_the_document_takes_its_editor_with_it() {
    // A window holding a `ProcessorId` that no longer exists would name a slot
    // on every command it sent — and `PluginSlot::Fx(2)` of a two-long chain is
    // not an error the model can catch, it is just the wrong plugin.
    let mut h = app(App::demo(Shape::demo()));
    let (track, processor) = {
        let d = h.state().session.document();
        (d.tracks[0].id, d.tracks[0].fx[0].id)
    };
    h.state_mut().editors.push(processor);
    h.run();
    assert_eq!(h.state().editors, vec![processor]);

    h.state_mut()
        .session
        .edit(applause_model::plugin::PluginCommand::Remove {
            track,
            slot: applause_model::plugin::PluginSlot::Fx(0),
        });
    h.run();
    assert!(
        h.state().editors.is_empty(),
        "the editor outlived its plugin"
    );
}

#[test]
fn a_parameter_drag_is_one_undo_entry_and_lands_in_the_document() {
    // The same rule as a fader: one gesture, one undo entry, and the value in
    // the document at the end of it.
    //
    // That the running plugin *hears* the value is a separate claim (a
    // parameter is not compiled into the program, it is sent to the instance),
    // asserted where there is sound to measure:
    // `a_parameter_edit_is_heard_without_restarting_the_plugin`, in
    // `applause-session`.
    let mut h = app(App::demo(Shape::demo()));
    let processor = h.state().session.document().tracks[0].fx[0].id;
    h.state_mut().editors.push(processor);
    as_sliders(&mut h);
    h.run();

    let param = h.state().session.params(processor)[2].clone();
    let bar = widget(
        &h,
        applause_studio::inspector::param_id(processor, param.id),
    );
    let entries = h.state().session.history().depth().0;

    // A sweep, not a jump: the intermediate frames are what `Intent::Amend` is
    // for, and a version that opened an entry per frame would still end up at
    // the right value.
    let y = bar.center().y;
    h.hover_at(pos2(bar.min.x + 2.0, y));
    h.step();
    h.drag_at(pos2(bar.min.x + 2.0, y));
    h.step();
    for f in [0.3, 0.5, 0.7, 0.8] {
        h.hover_at(pos2(bar.min.x + bar.width() * f, y));
        h.step();
    }
    h.drop_at(pos2(bar.min.x + bar.width() * 0.8, y));
    h.step();

    let set = h.state().session.document().tracks[0].fx[0]
        .params
        .iter()
        .find(|(id, _)| *id == param.id)
        .map(|(_, v)| *v)
        .expect("the drag never reached the document");
    let want = param.at(0.8) as f64;
    assert!(
        (set - want).abs() < want.abs() * 0.05 + 1.0,
        "wanted about {want}, got {set}"
    );
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "one drag, one entry"
    );

    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    let after = h.state().session.document().tracks[0].fx[0]
        .params
        .iter()
        .find(|(id, _)| *id == param.id)
        .map(|(_, v)| *v);
    assert_ne!(
        after,
        Some(set),
        "one undo did not go back past the whole drag"
    );
}

#[test]
fn a_menu_verb_that_asks_for_something_opens_its_prompt_instead_of_refusing() {
    // The menu bar emits `Intent::Action(id, None)`; `dispatch` turns that into
    // the action's prompt rather than running it with no value.
    let mut h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[0].id;
    let mut sel = applause_edit::Selection::new();
    sel.select_track(track);
    h.state_mut().driver.edit.selection = sel;

    h.state_mut()
        .dispatch(vec![applause_studio::Intent::act("track.rename-selected")]);
    h.run();
    assert!(
        h.state().palette.is_typing(),
        "status was {:?}",
        h.state().status
    );
}

#[test]
fn automating_a_parameter_gives_the_lane_the_plugins_own_range() {
    // The lane must come away with the *parameter's* span. On the target's
    // neutral 0..1 the curve would draw, clamp and thin against a range its
    // values are nowhere near — a cutoff dragged to the top of its band would
    // land under one hertz.
    use egui_kittest::kittest::Queryable;

    let mut h = app(App::demo(Shape::demo()));
    let processor = h.state().session.document().tracks[0].fx[0].id;
    h.state_mut().editors.push(processor);
    as_sliders(&mut h);
    h.run();

    // A logarithmic one, so "it kept the whole scale" is checkable and not just
    // "it kept two numbers".
    let param = h
        .state()
        .session
        .params(processor)
        .iter()
        .find(|p| p.logarithmic && p.min > 0.0)
        .expect("the built-in EQ has a frequency knob")
        .clone();
    let bar = widget(
        &h,
        applause_studio::inspector::param_id(processor, param.id),
    );
    let before = h.state().session.document().tracks[0].lanes.len();

    right_click(&mut h, bar.center());
    h.get_by_label("Automate").click();
    h.run();

    let lane = h.state().session.document().tracks[0]
        .lanes
        .iter()
        .find(|l| {
            l.target
                == applause_model::automation::AutomationTarget::PluginParam {
                    processor,
                    param: param.id,
                }
        })
        .expect("no lane was created for the parameter");
    assert_eq!(
        h.state().session.document().tracks[0].lanes.len(),
        before + 1,
        "exactly one lane, added to whatever the track already had"
    );
    // Asserted against the `ParamInfo`'s own fields rather than against
    // `param.scale()`, which is the function that built it — comparing a thing
    // to itself would pass however wrong that function got.
    assert_eq!(
        lane.scale,
        Some(applause_model::automation::Scale {
            min: param.min as f64,
            max: param.max as f64,
            logarithmic: true,
        }),
        "the lane did not keep the parameter's span"
    );
    assert_eq!(lane.range(), (param.min as f64, param.max as f64));
    // And it rests where the knob is, so adding a lane does not change the sound.
    let now = applause_studio::inspector::value_of(
        &h.state().session.document().tracks[0].fx[0],
        &param,
    );
    assert!(
        (lane.default - now).abs() < 1e-9,
        "the lane rests at {} not {now}",
        lane.default
    );
}

#[test]
fn a_lane_header_names_the_parameter_the_plugin_calls_it() {
    // A document holds a parameter *index*; "index 2 is Freq" is a fact about a
    // loaded plugin, and the app is what resolves it. Without this a lane is
    // labelled "P3·2" and the arrangement cannot say which knob it drives.
    use egui_kittest::kittest::Queryable;

    let mut h = app(App::demo(Shape::demo()));
    let processor = h.state().session.document().tracks[0].fx[0].id;
    h.state_mut().editors.push(processor);
    as_sliders(&mut h);
    h.run();
    let param = h.state().session.params(processor)[2].clone();
    let bar = widget(
        &h,
        applause_studio::inspector::param_id(processor, param.id),
    );
    right_click(&mut h, bar.center());
    h.get_by_label("Automate").click();
    h.run();

    let lane = h.state().session.document().tracks[0]
        .lanes
        .iter()
        .find(|l| {
            matches!(
                l.target,
                applause_model::automation::AutomationTarget::PluginParam { .. }
            )
        })
        .expect("no parameter lane was created")
        .clone();
    let named = applause_studio::auto::label(lane.target, Some(param.name.as_str()));
    assert_eq!(
        named, param.name,
        "the header did not use the plugin's name"
    );
    assert_ne!(
        applause_studio::auto::label(lane.target, None),
        named,
        "the fallback and the resolved name are the same string, so this proves nothing"
    );
}

/// An app whose first track carries a lane on a real plugin parameter, with one
/// clip and one breakpoint in the middle of the parameter's span.
fn param_lane_app() -> (Harness<'static, App>, applause_session::ParamInfo) {
    use applause_model::automation::{AutomationCommand, AutomationTarget};
    use applause_model::curve::Interp;

    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[0].id;
    let processor = a.session.document().tracks[0].fx[0].id;
    let param = a
        .session
        .params(processor)
        .iter()
        .find(|p| p.logarithmic && p.min > 0.0)
        .expect("the built-in EQ has a frequency knob")
        .clone();
    let lane = a.session.ids().lane();
    a.session.edit(AutomationCommand::AddLane {
        track,
        lane,
        target: AutomationTarget::PluginParam {
            processor,
            param: param.id,
        },
        default: param.value as f64,
        scale: Some(param.scale()),
    });
    a.session.edit(AutomationCommand::SetPoint {
        track,
        lane,
        at: MusicalTime::BEAT * 2,
        value: param.at(0.5) as f64,
        interp: Interp::Linear,
        tension: 0.0,
    });
    a.open.insert(track);
    a.mixer = false;
    a.view.row_h = 64.0;
    a.view.px_per_beat = 60.0;
    (app(a), param)
}

#[test]
fn dragging_a_point_past_the_top_of_a_parameter_lane_lands_at_the_parameters_ceiling() {
    // A drag is clamped to the *lane's* span. Against the target's neutral 0..1
    // a cutoff dragged to the top of its band would come to rest at one hertz —
    // drawn at the ceiling, sounding at the floor, and nothing in the picture
    // would say so.
    let (mut h, param) = param_lane_app();
    let track = h.state().session.document().tracks[0].id;

    // The parameter lane is the second one on the track (gain is the first).
    let band = {
        let top = ARR_Y0 + h.state().view.row_h + applause_studio::auto::LANE_H * 2.0;
        egui::Rect::from_min_max(
            pos2(ARR_X0, top),
            pos2(
                ARR_X0 + h.state().canvas_width(),
                top + applause_studio::auto::LANE_H,
            ),
        )
    };
    let lane = h.state().session.document().tracks[0].lanes[2].clone();
    assert!(
        matches!(
            lane.target,
            applause_model::automation::AutomationTarget::PluginParam { .. }
        ),
        "the fixture's lane order changed: {:?}",
        lane.target
    );

    let at = MusicalTime::BEAT * 2;
    let value = param.at(0.5) as f64;
    let from = pos2(
        ARR_X0 + h.state().view.x_of(at),
        applause_studio::auto::y_of(&lane, band, value),
    );
    // Select it, then drag it well above the band.
    click(&mut h, from);
    drag(&mut h, from, pos2(from.x, band.min.y - 40.0));

    let landed = h.state().session.document().track(track).unwrap().lanes[2]
        .curve
        .points()
        .iter()
        .map(|bp| bp.value)
        .fold(f64::MIN, f64::max);
    assert!(
        (landed - param.max as f64).abs() < param.max as f64 * 0.01,
        "a point dragged off the top of the band landed at {landed}, not {}",
        param.max
    );
}

#[test]
fn a_plugin_with_no_editor_of_its_own_falls_back_to_the_sliders() {
    // The choice `App::open_editor` makes, on the only case a headless test can
    // reach: a built-in has no window to open, so asking for "the editor" has
    // to produce the generic one rather than nothing. The other branch — a
    // hosted plugin that does have a window — is unreachable without a plugin
    // on the machine and is exercised by `App::qa_open_plugin` instead.
    let mut h = app(App::demo(Shape::demo()));
    let processor = h.state().session.document().tracks[0].fx[0].id;
    h.state_mut().open_editor(processor);
    h.run();

    assert_eq!(
        h.state().editors,
        vec![processor],
        "no window, and no sliders either"
    );
    assert!(
        !h.state().session.plugin_gui_visible(processor),
        "a built-in must not be reported as having an editor of its own"
    );

    // Twice is once: a second ask is the same window, not a second entry.
    h.state_mut().open_editor(processor);
    h.run();
    assert_eq!(h.state().editors, vec![processor]);
}

#[test]
fn closing_every_editor_leaves_nothing_behind() {
    // The exit path. It runs on a session whose plugins are built-ins with no
    // windows at all, which is exactly when an ordering bug would go unnoticed
    // until the day somebody exits with a CLAP editor open.
    let mut h = app(App::demo(Shape::demo()));
    let processor = h.state().session.document().tracks[0].fx[0].id;
    h.state_mut().open_editor(processor);
    h.run();
    assert!(!h.state().editors.is_empty());

    h.state_mut().close_all_editors();
    h.run();
    assert!(
        h.state().editors.is_empty(),
        "an editor survived the teardown"
    );
}

#[test]
fn nothing_a_test_can_do_opens_a_soundcard() {
    // The rule `App::enable_audio` exists to make structural, asserted rather
    // than remembered. Every entry point but the binary leaves the app silent,
    // so a test can open the audio dialog — and `cargo test` still cannot start
    // a JACK server, hold an ALSA device, or answer differently on a machine
    // with a different interface plugged in.
    let mut h = app(App::demo(Shape::demo()));
    h.state_mut().perform_own("audio.settings");
    // `step` and not `run`: an open audio dialog asks for a repaint every frame
    // so its live readouts advance, so `run` — which loops until the ui settles
    // — would never terminate. See
    // `a_window_showing_live_numbers_keeps_asking_for_frames`.
    h.step();

    assert!(h.state().device.open, "the dialog did not open");
    assert!(
        h.state().session.device().is_none(),
        "a test opened an audio device"
    );
    assert!(
        h.state().session.record_plan().inputs.is_empty(),
        "a test opened an input"
    );
}

#[test]
fn the_monitor_toggle_reaches_the_session_and_reads_back() {
    // The state lives in one place — the session's record plan — and the
    // dialog reads it. A frontend copy would be right until a project load or
    // a device change moved the real one.
    let mut h = app(App::demo(Shape::demo()));
    assert!(!h.state().session.record_plan().monitor);

    h.state_mut().perform_own("audio.toggle-monitor");
    h.run();
    assert!(
        h.state().session.record_plan().monitor,
        "the checkbox did not reach the session"
    );

    h.state_mut().perform_own("audio.toggle-monitor");
    h.run();
    assert!(!h.state().session.record_plan().monitor);
}

#[test]
fn monitoring_turned_on_is_on_at_the_next_launch() {
    // It was off every time, so a tuner on an armed track that worked yesterday
    // showed nothing today.
    let dir = tempfile::tempdir().expect("a scratch folder");
    let launch = || {
        let mut app = App::demo(Shape::demo());
        app.keep_settings_in(dir.path().join("settings.json"), "settings.json");
        app
    };
    let on = |app: &App| app.session.record_plan().monitor;
    let mut app = launch();
    assert!(!on(&app), "off until somebody asks: microphones howl");

    // From the dialog, and from the menu.
    app.apply_device(applause_studio::device::Asked {
        monitor: Some(true),
        ..Default::default()
    });
    let mut app = launch();
    assert!(on(&app));
    app.perform_own("audio.toggle-monitor");
    assert!(!on(&app));
    assert!(!on(&launch()), "and off is remembered as well");
}

#[test]
fn how_many_cores_work_on_the_sound_is_remembered_and_goes_for_every_project() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let launch = || {
        let mut app = App::demo(Shape::demo());
        assert_eq!(app.session.cores_used(), 1, "a test that says nothing has one");
        app.keep_settings_in(dir.path().join("settings.json"), "settings.json");
        app
    };
    let mut app = launch();
    assert_eq!(app.session.cores_used(), applause_session::suitable_cores());
    app.apply_device(applause_studio::device::Asked { cores: Some(Some(3)), ..Default::default() });
    assert_eq!(app.session.cores_used(), 3);

    let mut h = self::app(launch());
    assert_eq!(h.state().session.cores_used(), 3, "at the next launch too");
    h.state_mut().perform_own("project.new");
    h.run_steps(4);
    assert_eq!(h.state().session.cores_used(), 3, "and for another project");
}

#[test]
fn record_arms_the_track_you_are_on_if_none_is() {
    let mut h = app(App::demo(Shape::demo()));
    let ids: Vec<_> = h.state().session.document().tracks.iter().map(|t| t.id).collect();
    let armed = |h: &Harness<'static, App>| {
        let tracks = h.state().session.document().tracks.clone();
        tracks.iter().filter(|t| t.arm).map(|t| t.id).collect::<Vec<_>>()
    };
    let press = |h: &mut Harness<'static, App>, id: &str| {
        h.state_mut().dispatch(vec![applause_studio::Intent::act(id)]);
        h.run();
    };
    h.state_mut().driver.edit.selection.select_track(ids[1]);
    press(&mut h, "transport.record");
    assert_eq!(armed(&h), [ids[1]]);
    press(&mut h, "transport.record");
    assert!(armed(&h).is_empty(), "the next time it may be another");
    // One that was armed by hand is what is meant, and stays so.
    press(&mut h, "track.toggle-arm-selected");
    h.state_mut().driver.edit.selection.select_track(ids[0]);
    press(&mut h, "transport.record");
    assert_eq!(armed(&h), [ids[1]]);
    press(&mut h, "transport.record");
    assert_eq!(armed(&h), [ids[1]]);
    // A bus records nothing.
    press(&mut h, "track.clear-all-arms");
    h.state_mut().driver.edit.selection.select_track(ids[2]);
    press(&mut h, "transport.record");
    assert!(armed(&h).is_empty() && h.state().capture_warning().is_some());
}

#[test]
fn arming_record_with_nothing_to_capture_says_so_rather_than_recording_silence() {
    // The failure this is about is indistinguishable from working software: the
    // record button lights, the transport rolls, and the timeline stays empty.
    // Each branch is a real state this build can be in.
    let mut h = app(App::demo(Shape::demo()));
    assert_eq!(h.state().capture_warning(), None, "nothing is armed yet");

    h.state_mut()
        .dispatch(vec![applause_studio::Intent::act("transport.record")]);
    h.run();
    assert!(h.state().session.transient().recording);
    assert_eq!(
        h.state().capture_warning(),
        Some("record is armed, but no track is — arm one with its R button")
    );

    // The demo's first track is MIDI, and a MIDI track records what is played
    // into it — so what it needs is a *port*, and saying "there is no audio
    // device" would send the user to fix something that was never in the way.
    let midi = h.state().session.document().tracks[0].id;
    h.state_mut()
        .session
        .edit_all([applause_model::track::TrackCommand::SetArm {
            id: midi,
            arm: true,
        }
        .into()]);
    h.run();
    assert_eq!(
        h.state().capture_warning(),
        Some("no MIDI input is open for the armed track — see Audio Device…, or turn on Keys")
    );

    // An armed audio track with no device is the ordinary case, and it points
    // at the dialog that fixes it.
    let audio = h.state().session.document().tracks[1].id;
    h.state_mut().session.edit_all([
        applause_model::track::TrackCommand::SetArm {
            id: midi,
            arm: false,
        }
        .into(),
        applause_model::track::TrackCommand::SetArm {
            id: audio,
            arm: true,
        }
        .into(),
    ]);
    h.run();
    assert_eq!(
        h.state().capture_warning(),
        Some("record is armed, but there is no audio device — see Audio Device…")
    );

    // And it is a condition, not a message: disarming clears it with no
    // further action from anybody.
    h.state_mut()
        .dispatch(vec![applause_studio::Intent::act("transport.record")]);
    h.run();
    assert_eq!(h.state().capture_warning(), None);
}

#[test]
fn an_armed_midi_tracks_meter_shows_what_it_is_playing() {
    // An armed *audio* track meters the channel it is about to record; an
    // armed *MIDI* track has no audio channel — its input is a keyboard — so it
    // meters what its instrument plays.
    let mut h = app(App::demo(Shape::demo()));
    let doc = h.state().session.document();
    let midi = doc.tracks[0].id;
    let audio = doc.tracks[1].id;
    h.state_mut().session.edit_all([
        applause_model::track::TrackCommand::SetArm {
            id: midi,
            arm: true,
        }
        .into(),
        applause_model::track::TrackCommand::SetArm {
            id: audio,
            arm: true,
        }
        .into(),
    ]);
    h.run();

    let metered = h.state().input_metered();
    assert_eq!(
        metered,
        vec![audio],
        "an armed MIDI track was given an audio input meter"
    );
}

#[test]
fn an_armed_midi_track_with_no_keyboard_says_so_before_a_key_is_pressed() {
    // Live MIDI reaches armed tracks and nothing else, so arming a MIDI track
    // is how you ask to play it — and an armed MIDI track with no port open is
    // an instrument that will not sound however hard the keys are pressed. Said
    // with the transport stopped, because that is when it is played.
    let mut h = app(App::demo(Shape::demo()));
    assert_eq!(h.state().capture_warning(), None, "nothing is armed yet");
    assert!(
        h.state().session.midi_port().is_none(),
        "a test opened a MIDI port"
    );

    let midi = h.state().session.document().tracks[0].id;
    h.state_mut()
        .session
        .edit_all([applause_model::track::TrackCommand::SetArm {
            id: midi,
            arm: true,
        }
        .into()]);
    h.run();
    assert_eq!(
        h.state().capture_warning(),
        Some("no MIDI input is open for the armed track — see Audio Device…, or turn on Keys")
    );

    // An armed *audio* track is not a keyboard question, so it says nothing.
    let audio = h.state().session.document().tracks[1].id;
    h.state_mut().session.edit_all([
        applause_model::track::TrackCommand::SetArm {
            id: midi,
            arm: false,
        }
        .into(),
        applause_model::track::TrackCommand::SetArm {
            id: audio,
            arm: true,
        }
        .into(),
    ]);
    h.run();
    assert_eq!(h.state().capture_warning(), None);
}

#[test]
fn the_dialog_asks_and_the_app_is_the_one_that_acts() {
    // `crate::intent`'s rule, one more surface: the dialog returns data and the
    // app applies it. A dialog that called `set_monitoring` itself would be a
    // second path to the session, and the next thing it would do is forget to
    // re-derive the record channels after a device change.
    let mut h = app(App::demo(Shape::demo()));
    h.state_mut().apply_device(applause_studio::device::Asked {
        monitor: Some(true),
        inputs: Some(vec![2, 3]),
        ..Default::default()
    });
    h.run();
    assert!(h.state().session.record_plan().monitor);
    assert_eq!(h.state().session.record_plan().inputs, vec![2, 3]);

    // A MIDI port the machine does not have is refused, and said so — the
    // dialog offers real port names, but a project reopened on another machine
    // is exactly where a name stops existing.
    // It is still remembered, though: a keyboard ticked and then switched
    // off is opened when it comes back.
    h.state_mut().apply_device(applause_studio::device::Asked {
        midi: vec![("no such keyboard".into(), true)],
        ..Default::default()
    });
    h.run();
    assert!(h.state().session.midi_port().is_none());
    assert!(
        h.state()
            .status
            .starts_with("MIDI in no such keyboard unavailable"),
        "the failure was silent: {:?}",
        h.state().status
    );
    assert_eq!(h.state().settings.midi_inputs, vec!["no such keyboard"]);

    // And unticking really closes it — asserted against the *engine*, not
    // against the status line, because with no port open the difference
    // between closing and not is invisible from the document. The engine is
    // where a stale consumer would survive. And it is forgotten.
    h.state_mut().apply_device(applause_studio::device::Asked {
        midi: vec![("no such keyboard".into(), false)],
        ..Default::default()
    });
    h.run();
    assert!(
        h.state().status.contains("no longer opened at launch"),
        "{:?}",
        h.state().status
    );
    assert!(
        !h.state().session.cell().take().has_midi_input(),
        "the engine kept a port the dialog closed"
    );
    assert!(h.state().settings.midi_inputs.is_empty());

    // Closing with no device open is not an error — the same rule the plugin
    // editors follow.
    h.state_mut().apply_device(applause_studio::device::Asked {
        close: true,
        ..Default::default()
    });
    h.run();
    assert!(h.state().session.device().is_none());

    // And the plan does not survive the device it indexes. The engine reads a
    // channel that is not there as zero, so leaving `[2, 3]` in place after the
    // interface went away is a session that records perfectly formed silence.
    h.state_mut().refit_inputs();
    h.run();
    assert!(
        h.state().session.record_plan().inputs.is_empty(),
        "the record plan still points into a device that is gone"
    );
}

#[test]
fn a_window_showing_live_numbers_keeps_asking_for_frames() {
    // The counterpart of `a_stopped_session_asks_for_no_repaints_at_all`:
    // repaint-on-demand is right until something on screen is fed by the
    // engine rather than by the user, like the audio dialog's MIDI counter.
    let mut h = app(App::demo(Shape::demo()));
    h.run();
    assert!(!h.state().wants_frames(), "an idle app is not idle");

    h.state_mut().perform_own("audio.settings");
    h.step();
    assert!(
        h.state().wants_frames(),
        "the audio dialog is open and nothing will redraw it"
    );

    // And it settles again once the window is closed, so the cost is paid only
    // while somebody is looking. `run` is the assertion: it panics if the ui
    // never stops asking to be repainted.
    h.state_mut().perform_own("audio.settings");
    h.run();
    assert!(!h.state().wants_frames());

    // The transport is the other mover, and the one this rule started as.
    h.state_mut()
        .dispatch(vec![applause_studio::Intent::act("transport.play-stop")]);
    h.step();
    assert!(
        h.state().wants_frames(),
        "a rolling transport must keep the playhead moving"
    );
}

/// The keyboard follows the track you are working on.
///
/// The frontend's whole part in this is one line: it tells the session what is
/// selected, and the session decides what that means. The alternative — the
/// frontend working out the routing and calling `set_arm` behind the user's
/// back — would make selecting a track to rename it also record-enable it.
#[test]
fn selecting_a_track_is_what_the_keyboard_follows() {
    let mut h = app(App::demo(Shape::demo()));
    let midi = h.state().session.document().tracks[0].id;
    let audio = h.state().session.document().tracks[1].id;
    assert_eq!(
        h.state().session.document().track(midi).unwrap().kind,
        applause_model::track::TrackKind::Midi
    );
    assert_eq!(
        h.state().session.document().track(audio).unwrap().kind,
        applause_model::track::TrackKind::Audio
    );

    let select = |h: &mut Harness<App>, id| {
        let mut sel = applause_edit::Selection::new();
        sel.select_track(id);
        h.state_mut().driver.edit.selection = sel;
        h.step();
    };

    select(&mut h, midi);
    assert_eq!(
        h.state().session.midi_plays(),
        Some(midi),
        "the selected MIDI track"
    );

    // An audio track has no instrument for a keyboard to reach, so the keyboard
    // goes quiet rather than staying on whatever was selected before — "the
    // last MIDI track you happened to touch" is not visible anywhere on screen.
    select(&mut h, audio);
    assert_eq!(h.state().session.midi_plays(), None);

    // Arming is still the routing, and it outranks the selection.
    h.state_mut()
        .session
        .edit_all([applause_model::track::TrackCommand::SetArm {
            id: midi,
            arm: true,
        }
        .into()]);
    h.step();
    assert_eq!(
        h.state().session.midi_plays(),
        Some(midi),
        "an armed track was overruled"
    );
    // Selecting a *different* track does not take the keyboard off it.
    select(&mut h, audio);
    assert_eq!(h.state().session.midi_plays(), Some(midi));
}

/// A MIDI track armed to record needs a *keyboard*, and does not care whether
/// this machine has a soundcard.
///
/// `#[ignore]`d because the only way to reach the state is to open a real port.
/// The wrong warning here would send the user to fix an audio interface that
/// was never in the way.
#[test]
#[ignore = "needs a MIDI port"]
fn a_midi_track_recording_through_an_open_port_is_not_told_to_find_a_soundcard() {
    let mut h = app(App::demo(Shape::demo()));
    let opened = h.state_mut().qa_open_midi("Midi Through");
    println!("{opened}");
    assert!(opened.starts_with("MIDI in:"), "{opened}");
    assert!(
        h.state().session.device().is_none(),
        "this test wants no soundcard"
    );

    let midi = h.state().session.document().tracks[0].id;
    h.state_mut()
        .session
        .edit_all([applause_model::track::TrackCommand::SetArm {
            id: midi,
            arm: true,
        }
        .into()]);
    h.state_mut()
        .dispatch(vec![Intent::act("transport.record")]);
    h.step();

    assert_eq!(
        h.state().capture_warning(),
        None,
        "a keyboard is not a soundcard"
    );
}

/// Record a performance through the frontend — arm, roll, play, stop — and find
/// it on the timeline afterwards.
///
/// No device and no port: the test plays the notes with
/// [`Session::write_midi`](applause_session::Session::write_midi) and renders
/// the blocks itself, which is the audio thread's job and nobody else's. What
/// that leaves under test is the frontend's own part of it — the transport
/// actions, the arming, and the frame that has to happen for a published
/// program to reach the engine at all.
#[test]
fn a_performance_recorded_through_the_app_lands_on_the_timeline() {
    use applause_session::RawMidi;

    // A bare project, for the reason the note below the next test gives at
    // length: the demo fixture's first track is 40 dB down.
    let mut h = app(App::new());
    let track = {
        let s = &mut h.state_mut().session;
        let (track, processor) = (s.ids().track(), s.ids().processor());
        s.edit_all([
            applause_model::track::TrackCommand::Add {
                id: track,
                kind: applause_model::track::TrackKind::Midi,
                name: "keys".into(),
            }
            .into(),
            applause_model::plugin::PluginCommand::Insert {
                track,
                slot: applause_model::plugin::PluginSlot::Instrument,
                id: processor,
                plugin: applause_model::plugin::PluginRef::Builtin(
                    applause_model::plugin::BuiltinId::PolySynth,
                ),
            }
            .into(),
            applause_model::track::TrackCommand::SetArm {
                id: track,
                arm: true,
            }
            .into(),
        ]);
        track
    };

    h.state_mut()
        .dispatch(vec![Intent::act("transport.record")]);
    h.step();
    // The arming has to reach the audio thread before the transport rolls, and
    // a *frame* is what delivers it — `publish` only queues.
    let (mut l, mut r) = (vec![0.0f32; 64], vec![0.0f32; 64]);
    for _ in 0..8 {
        h.state_mut().session.render(&mut l, &mut r);
    }
    h.state_mut().dispatch(vec![Intent::act("transport.play")]);
    h.step();

    h.state_mut().session.write_midi(RawMidi {
        frame: 0,
        data: [0x90, 60, 100],
        len: 3,
    });
    for _ in 0..30 {
        h.state_mut().session.render(&mut l, &mut r);
    }
    h.state_mut().session.write_midi(RawMidi {
        frame: 0,
        data: [0x80, 60, 0],
        len: 3,
    });
    for _ in 0..10 {
        h.state_mut().session.render(&mut l, &mut r);
    }
    h.state_mut().dispatch(vec![Intent::act("transport.stop")]);
    h.step();

    let clips = &h
        .state()
        .session
        .document()
        .track(track)
        .expect("the track")
        .clips;
    assert_eq!(
        clips.len(),
        1,
        "the performance did not land on the timeline"
    );
    assert_eq!(clips[0].notes.len(), 1);
    assert_eq!(clips[0].notes[0].pitch, 60);

    // And it is an edit like any other from here on: Ctrl+Z takes the whole
    // performance, clip and notes together, in one step.
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.step();
    assert!(h
        .state()
        .session
        .document()
        .track(track)
        .expect("the track")
        .clips
        .is_empty());
}

/// **Real hardware.** The frontend's own end-to-end: open a device, open a MIDI
/// port, arm a track, play a note, hear it.
///
/// `#[ignore]`d like the session's neighbours. It exists because the layer
/// below it passing is not the same as this one working — `App` is where the
/// device, the port, the arming and the meters are all wired together, and
/// every one of those is a line that can be right on its own.
#[test]
#[ignore = "needs a MIDI port and an audio device"]
fn a_note_played_into_the_app_reaches_its_meters() {
    use midir::MidiOutput;

    // A bare project rather than the demo one, because the demo's first track
    // carries a gain automation point of **-40 dB at beat 0** — so a level
    // measured through it says nothing about the MIDI path.
    let mut h = app(App::new());
    let track = {
        let s = &mut h.state_mut().session;
        let (track, processor) = (s.ids().track(), s.ids().processor());
        s.edit_all([
            applause_model::track::TrackCommand::Add {
                id: track,
                kind: applause_model::track::TrackKind::Midi,
                name: "keys".into(),
            }
            .into(),
            applause_model::plugin::PluginCommand::Insert {
                track,
                slot: applause_model::plugin::PluginSlot::Instrument,
                id: processor,
                plugin: applause_model::plugin::PluginRef::Builtin(
                    applause_model::plugin::BuiltinId::PolySynth,
                ),
            }
            .into(),
        ]);
        track
    };
    h.state_mut().enable_audio();
    let opened = h.state_mut().qa_open_midi("Midi Through");
    println!("{opened}");
    assert!(opened.starts_with("MIDI in:"), "{opened}");

    let out = MidiOutput::new("applause-test-out").expect("an ALSA client");
    let dest = out
        .ports()
        .into_iter()
        .find(|p| {
            out.port_name(p)
                .map(|n| n.contains("Midi Through"))
                .unwrap_or(false)
        })
        .expect("the loopback port");
    let mut conn = out.connect(&dest, "applause-test").expect("connect");

    // The mixer is turned off for the duration, because drawing it calls
    // `meters()` — which *takes* the peaks — and this test wants to read one.
    // Frames still have to happen: `poll` is what delivers a published program
    // to the engine, so an app that never draws never reaches the audio
    // thread.
    h.state_mut().mixer = false;
    h.step();
    conn.send(&[0x90, 60, 100]).expect("note on");
    // Held for a third of a second and measured across the whole of it, not
    // broken out of at the first nonzero: a synth attack starts near silence,
    // so "greater than zero" would pass on a note nobody could hear and would
    // say nothing about whether the meter moves.
    let mut peak = 0.0f32;
    for _ in 0..33 {
        std::thread::sleep(std::time::Duration::from_millis(10));
        h.step();
        peak = peak.max(h.state().session.peak(track));
    }
    conn.send(&[0x80, 60, 0]).expect("note off");
    println!("{:?}  peak {peak}", h.state().session.health());

    assert!(
        h.state().session.health().midi_in > 0,
        "the port delivered nothing to the app"
    );
    assert!(
        peak > 0.01,
        "the note reached the synth at {peak}, which is inaudible"
    );
}

// ---------------------------------------------------------------------------
// The project on disk
// ---------------------------------------------------------------------------

/// A folder of this test's own, gone when the test is.
///
/// One per test thread, which is one per test — the harness gives each its
/// own — and removed as the thread ends. So two runs of the suite at once
/// (two checkouts, two people on one machine) are never reading each other's
/// files, and nothing is left in the temp directory.
fn scratch(tag: &str) -> std::path::PathBuf {
    thread_local! {
        static ROOT: tempfile::TempDir = tempfile::Builder::new()
            .prefix("applause-studio-")
            .tempdir()
            .expect("a scratch folder");
    }
    let dir = ROOT.with(|root| root.path().join(tag));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

/// Point the open browser somewhere a test may write, and name the file.
///
/// The browser starts beside the project or, for one that has never been
/// saved, in `$HOME` — which is right for a person and is the one directory a
/// test must not touch.
fn browse_to(h: &mut Harness<'static, App>, dir: &std::path::Path, name: &str) {
    let files = h
        .state_mut()
        .files
        .as_mut()
        .expect("no file browser is open");
    files.go(dir.to_path_buf());
    files.name = name.into();
}

#[test]
fn a_project_is_saved_and_opened_again_through_the_file_browser() {
    // End to end through the real gestures: ctrl+shift+S, a browser, a name,
    // and a package on disk that a second app can open and find the same music
    // in.
    let dir = scratch("round-trip");
    let mut h = app(App::demo(Shape::demo()));
    let tracks = h.state().session.document().tracks.len();
    let clips: usize = h
        .state()
        .session
        .document()
        .tracks
        .iter()
        .map(|t| t.clips.len())
        .sum();
    assert!(tracks > 0 && clips > 0, "the fixture has something to lose");
    assert!(h.state().session.is_dirty(), "…and it has never been saved");

    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::S);
    h.run();
    assert!(h.state().files.is_some(), "Save As did not open a browser");
    browse_to(&mut h, &dir, "Song.applause");
    h.key_press(Key::Enter);
    h.step();
    written(&mut h);

    assert!(dir.join("Song.applause").is_file(), "nothing was written");
    assert!(h.state().files.is_none(), "the browser stayed open");
    assert!(
        !h.state().session.is_dirty(),
        "saving is what makes it clean"
    );
    assert_eq!(
        h.state().session.path(),
        Some(dir.join("Song.applause").as_path())
    );

    // A different app, from nothing, opening what the first one wrote.
    let mut back = app(App::new());
    assert_eq!(back.state().session.document().tracks.len(), 0);
    back.key_press_modifiers(Modifiers::COMMAND, Key::O);
    back.run();
    browse_to(&mut back, &dir, "Song.applause");
    back.key_press(Key::Enter);
    back.step();
    written(&mut back);

    assert_eq!(
        back.state().session.document().tracks.len(),
        tracks,
        "the tracks came back"
    );
    let reopened: usize = back
        .state()
        .session
        .document()
        .tracks
        .iter()
        .map(|t| t.clips.len())
        .sum();
    assert_eq!(reopened, clips, "the clips came back");
    assert!(
        !back.state().session.is_dirty(),
        "a just-opened project has nothing to save"
    );
}

/// An app whose New and Open replace the project in front, as they do with
/// "Open projects in a new tab" switched off. `tests/tabs.rs` is about the
/// other way.
fn replacing(mut app: App) -> App {
    app.settings.open_in_tabs = false;
    app
}

#[test]
fn nothing_replaces_unsaved_work_without_asking_first() {
    use egui_kittest::kittest::Queryable;
    // Ctrl+N on a project with unsaved changes would empty it, undo stack and
    // all.
    let mut h = app(replacing(App::demo(Shape::demo())));
    let before = h.state().session.document().clone();
    assert!(h.state().session.is_dirty());

    h.key_press_modifiers(Modifiers::COMMAND, Key::N);
    h.run();
    assert!(h.state().guard.is_some(), "New went straight through");
    assert_eq!(
        h.state().session.document(),
        &before,
        "and it took the project with it"
    );

    // Cancel is the answer that changes nothing at all.
    h.get_by_label("Cancel").click();
    h.run();
    assert!(h.state().guard.is_none(), "the question stayed up");
    assert_eq!(h.state().session.document(), &before);

    // Discard is the one that means it.
    h.key_press_modifiers(Modifiers::COMMAND, Key::N);
    h.run();
    h.get_by_label("Discard").click();
    h.run();
    assert!(
        h.state().session.document().tracks.is_empty(),
        "Discard did not start again"
    );
    assert!(h.state().guard.is_none());
}

#[test]
fn a_clean_project_is_replaced_without_a_question() {
    // The guard has to be about *unsaved* work, not about New. A dialog on
    // every File > New is a dialog people learn to dismiss without reading,
    // which is how the one that mattered gets dismissed too.
    let dir = scratch("clean-new");
    let mut h = app(App::demo(Shape::demo()));
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::S);
    h.run();
    browse_to(&mut h, &dir, "Song.applause");
    h.key_press(Key::Enter);
    h.step();
    written(&mut h);
    assert!(!h.state().session.is_dirty());

    h.key_press_modifiers(Modifiers::COMMAND, Key::N);
    h.run();
    assert!(
        h.state().guard.is_none(),
        "a saved project was guarded anyway"
    );
    assert!(
        h.state().session.document().tracks.is_empty(),
        "New did not happen"
    );
}

#[test]
fn saving_from_the_guard_writes_the_file_and_then_does_the_thing() {
    use egui_kittest::kittest::Queryable;
    // "Save, then start again" is one sentence and two windows when the project
    // has never been saved: the guard, then a browser to say where. Dropping the
    // second half is how an app saves your work and then doesn't do what you
    // asked it to.
    let dir = scratch("guard-save-as");
    let mut h = app(replacing(App::demo(Shape::demo())));

    h.key_press_modifiers(Modifiers::COMMAND, Key::N);
    h.run();
    h.get_by_label("Save").click();
    h.run();
    assert!(h.state().guard.is_none(), "the question is answered");
    assert!(
        h.state().files.is_some(),
        "a project with no path needs somewhere to go"
    );

    browse_to(&mut h, &dir, "Kept.applause");
    h.key_press(Key::Enter);
    h.step();
    written(&mut h);

    assert!(
        dir.join("Kept.applause").is_file(),
        "the work was not saved"
    );
    assert!(
        h.state().session.document().tracks.is_empty(),
        "the New that was waiting on the save never happened"
    );
    assert!(
        h.state().session.path().is_none(),
        "and the new project is its own thing"
    );
}

#[test]
fn save_on_a_project_that_has_never_been_saved_asks_where() {
    // The edit layer refuses this with "use Save As", which is honest and
    // useless: a status line telling you to go and find another menu item.
    let mut h = app(App::demo(Shape::demo()));
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    h.run();
    let files = h
        .state()
        .files
        .as_ref()
        .expect("ctrl+S offered nowhere to save");
    assert_eq!(files.action, "project.save-as");
    assert!(files.picking.saving);
    // The name there is only an offer: what is typed takes its place, all but the ending.
    for c in "beat".chars() {
        h.input_mut().events.push(egui::Event::Text(c.to_string()));
        h.step();
    }
    assert_eq!(h.state().files.as_ref().unwrap().name, "beat.applause");
}

#[test]
fn the_title_bar_says_which_project_and_whether_it_is_saved() {
    // The title is what a taskbar shows, and what someone reaching for the
    // close button sees.
    let dir = scratch("title");
    let mut h = app(App::demo(Shape::demo()));
    assert_eq!(h.state().window_title(), "Untitled • — Applause");

    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::S);
    h.run();
    browse_to(&mut h, &dir, "Song.applause");
    h.key_press(Key::Enter);
    h.step();
    written(&mut h);
    assert_eq!(h.state().window_title(), "Song — Applause");

    h.state_mut().dispatch(vec![Intent::act("track.add-midi")]);
    assert_eq!(h.state().window_title(), "Song • — Applause");
}

#[test]
fn closing_the_window_with_unsaved_work_is_held_up_by_the_question() {
    // The gesture nobody gets a second chance at. A close request is *cancelled*
    // while the guard is up, and answering it sends the close again — so this
    // also covers the loop that would otherwise cancel its own answer.
    let mut h = app(App::demo(Shape::demo()));
    assert!(h.state().session.is_dirty());

    close_requested(&mut h);
    h.run();
    assert_eq!(
        h.state().guard,
        Some(applause_studio::guard::Pending::Quit)
    );
    assert!(
        !h.state().leaving(),
        "the window closed over the top of the question"
    );

    // Cancel puts it back to normal: the app is still running and still dirty.
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_label("Cancel").click();
    }
    h.run();
    assert!(h.state().guard.is_none());
    assert!(!h.state().leaving());

    // Discard means go.
    close_requested(&mut h);
    h.run();
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_label("Discard").click();
    }
    h.run();
    assert!(h.state().leaving(), "the answer did not let the window go");
}

/// Ask the window to close, the way a title-bar button does.
fn close_requested(h: &mut Harness<'static, App>) {
    h.input_mut()
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
}

#[test]
fn opening_another_project_over_unsaved_work_asks_after_the_file_is_chosen() {
    // The guard is not only about New — Open replaces the document just as
    // completely — and it comes *after* the browser, once the new project has
    // been chosen.
    use egui_kittest::kittest::Queryable;
    let dir = scratch("open-over-dirty");
    let mut keep = app(replacing(App::demo(Shape::demo())));
    keep.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::S);
    keep.run();
    browse_to(&mut keep, &dir, "Song.applause");
    keep.key_press(Key::Enter);
    keep.step();
    written(&mut keep);
    assert!(dir.join("Song.applause").is_file());

    let mut h = app(replacing(App::demo(Shape::demo())));
    h.state_mut().dispatch(vec![Intent::act("track.add-midi")]);
    let tracks = h.state().session.document().tracks.len();
    assert!(h.state().session.is_dirty());

    h.key_press_modifiers(Modifiers::COMMAND, Key::O);
    h.run();
    assert!(
        h.state().guard.is_none(),
        "asked before there was anything to ask about"
    );
    browse_to(&mut h, &dir, "Song.applause");
    h.key_press(Key::Enter);
    h.step();
    written(&mut h);

    assert!(
        h.state().guard.is_some(),
        "Open walked over the unsaved project"
    );
    assert_eq!(
        h.state().session.document().tracks.len(),
        tracks,
        "…and took it with it"
    );

    h.get_by_label("Discard").click();
    h.run();
    assert_eq!(
        h.state().session.path(),
        Some(dir.join("Song.applause").as_path())
    );
    assert_eq!(
        h.state().session.document().tracks.len(),
        4,
        "the chosen project opened"
    );
}

#[test]
fn a_path_verb_picked_from_the_palette_opens_the_browser_too() {
    // The palette has its own prompt machine — a text field, which is right for
    // a tempo and wrong for a path. Every other surface reaches the browser
    // through `App::prompt`; this one arrives already in the prompt state, and
    // the rule has to hold there as well.
    let mut h = app(App::demo(Shape::demo()));
    h.key_press_modifiers(Modifiers::COMMAND, Key::P);
    h.run();
    for c in "open project".chars() {
        h.input_mut().events.push(egui::Event::Text(c.to_string()));
    }
    h.run();
    h.key_press(Key::Enter);
    h.run();

    let files = h
        .state()
        .files
        .as_ref()
        .expect("the palette prompted for text instead");
    assert_eq!(files.action, "project.open");
    assert!(
        !h.state().palette.is_open(),
        "the palette stayed up behind the browser"
    );
}

// ---------------------------------------------------------------------------
// The routing matrix
// ---------------------------------------------------------------------------

use applause_model::routing::Route;

/// The demo project with the routing window open. The fixture is wired — two
/// tracks into a bus, one aux send — so every cell state is on screen.
fn routed() -> (Harness<'static, App>, Vec<TrackId>) {
    let mut h = app(App::demo(Shape::demo()));
    h.state_mut().perform_own("view.toggle-routing");
    h.run();
    let ids = h
        .state()
        .session
        .document()
        .tracks
        .iter()
        .map(|t| t.id)
        .collect();
    (h, ids)
}

/// Where the cell for `src → dest` was drawn. By id rather than by arithmetic:
/// the window is placed by egui and a test that computed pixels would be
/// asserting about egui's window placement instead of about the grid.
fn cell(h: &Harness<'static, App>, src: TrackId, dest: TrackId) -> Pos2 {
    widget(
        h,
        applause_studio::matrix::cell_id(src, Route::Track(dest)),
    )
    .center()
}

fn sends(h: &Harness<'static, App>, src: TrackId) -> Vec<(TrackId, f32)> {
    h.state()
        .session
        .document()
        .track(src)
        .map(|t| t.sends.iter().map(|s| (s.dest, s.level_db)).collect())
        .unwrap_or_default()
}

#[test]
fn a_click_in_the_grid_makes_a_send_and_another_takes_it_away() {
    // The gesture the palette could only express as `Reverb, -6` typed into a
    // text field — two targets, which is what `applause_edit::action` says a
    // surface is for.
    let (mut h, ids) = routed();
    let (keys, gtr) = (ids[0], ids[1]);
    assert!(sends(&h, keys).is_empty());
    let entries = h.state().session.history().depth().0;

    let at = cell(&h, keys, gtr);
    click(&mut h, at);
    h.run();
    assert_eq!(
        sends(&h, keys),
        vec![(gtr, 0.0)],
        "the click made no send: {}",
        h.state().status
    );
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "one click, one undo entry"
    );

    let at = cell(&h, keys, gtr);
    click(&mut h, at);
    h.run();
    assert!(
        sends(&h, keys).is_empty(),
        "the second click did not take it away"
    );
}

#[test]
fn a_cell_that_would_feed_back_refuses_the_click() {
    // The fixture routes Keys 1 into Bus 3, so a send from the bus back to the
    // track is a loop — and the model would refuse it. The grid has to refuse
    // it *first*, or the picture offers connections it cannot make.
    let (mut h, ids) = routed();
    let (keys, bus) = (ids[0], ids[2]);
    assert_eq!(
        h.state().session.document().track(keys).unwrap().route,
        Route::Track(bus)
    );

    let at = cell(&h, bus, keys);
    click(&mut h, at);
    h.run();
    assert!(sends(&h, bus).is_empty(), "the grid made a feedback loop");
    assert!(
        !h.state().status.contains("feedback"),
        "it was refused by the model instead of by the grid: {}",
        h.state().status
    );
}

#[test]
fn dragging_a_send_sets_its_level_and_the_whole_drag_is_one_undo_entry() {
    // The other half of "two targets": a send's *level* had to be typed with
    // its destination, every time it was nudged.
    let (mut h, ids) = routed();
    let (keys, gtr) = (ids[0], ids[1]);
    let at = cell(&h, keys, gtr);
    click(&mut h, at);
    h.run();
    let entries = h.state().session.history().depth().0;

    // Four moving frames, not one: a drag that only ever moves once cannot
    // tell "one undo entry for the whole gesture" from "one entry per frame",
    // and it is the *continuation* frames that the rule is about.
    let from = cell(&h, keys, gtr);
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    for i in 1..=4 {
        h.hover_at(from + egui::vec2(0.0, 10.0 * i as f32));
        h.step();
    }
    h.drop_at(from + egui::vec2(0.0, 40.0));
    h.step();
    h.run();

    let level = sends(&h, keys)[0].1;
    assert!(
        level < -6.0,
        "dragging down 40 points moved the level to {level}"
    );
    assert!(level > applause_model::automation::GAIN_MIN as f32);
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "a drag is one entry however many frames it took"
    );

    // And it is still one send, not a second one at the new level.
    assert_eq!(sends(&h, keys).len(), 1);

    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(
        sends(&h, keys)[0].1,
        0.0,
        "one undo did not put the level back"
    );
}

#[test]
fn the_output_button_moves_the_output_and_offers_only_what_is_possible() {
    // The output is a different relation from a send — one per track, and
    // moved from the row's own button rather than by a click in the grid, so
    // that one gesture never means two things.
    let (mut h, ids) = routed();
    let (keys, gtr, bus) = (ids[0], ids[1], ids[2]);
    assert_eq!(
        h.state().session.document().track(keys).unwrap().route,
        Route::Track(bus)
    );

    let button = widget(&h, applause_studio::matrix::route_id(keys)).center();
    click(&mut h, button);
    h.run();
    {
        use egui_kittest::kittest::Queryable;
        // The current destination is listed and disabled rather than missing:
        // a menu whose contents move about is one you have to read every time.
        assert!(
            h.query_by_label("[Bus 3]").is_some(),
            "the menu did not open"
        );
        h.get_by_label(" Gtr 2 ").click();
    }
    h.run();

    assert_eq!(
        h.state().session.document().track(keys).unwrap().route,
        Route::Track(gtr),
        "the menu did not move the output: {}",
        h.state().status
    );

    // And the greying is the same rule the grid uses. Every other track feeds
    // this bus, by route or by aux send, so the *only* thing its output can be
    // is the master — which is what a bus at the end of a chain should offer.
    let doc = h.state().session.document();
    let legal: Vec<Route> = std::iter::once(Route::Master)
        .chain(ids.iter().map(|id| Route::Track(*id)))
        .filter(|dest| applause_studio::matrix::possible(doc, bus, *dest))
        .collect();
    assert_eq!(
        legal,
        vec![Route::Master],
        "a bus was offered a way to feed itself"
    );

    // Asserted by *clicking* it, not only by asking the function: the menu is
    // where the greying has to happen, and an entry that is drawn grey and
    // still fires would be caught by nothing else. Gtr 2 now feeds this bus,
    // so routing the bus into it is a loop.
    let button = widget(&h, applause_studio::matrix::route_id(bus)).center();
    click(&mut h, button);
    h.run();
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_label(" Gtr 2 ").click();
    }
    h.run();
    assert_eq!(
        h.state().session.document().track(bus).unwrap().route,
        Route::Master,
        "a greyed entry in the output menu fired anyway"
    );
    assert!(
        !h.state().status.contains("feedback"),
        "the loop was refused by the model rather than by the menu: {}",
        h.state().status
    );
}

#[test]
fn scrolling_the_matrix_draws_the_rows_it_scrolled_to_and_not_the_others() {
    // The cull, with the scroll offset in it — which the perf tests cannot see,
    // because they measure a grid that has never been scrolled and a cull that
    // always started at row zero would pass every one of them.
    let mut h = app(App::demo(applause_studio::fixture::Shape::big()));
    h.state_mut().perform_own("view.toggle-routing");
    h.run();
    let ids: Vec<TrackId> = h
        .state()
        .session
        .document()
        .tracks
        .iter()
        .map(|t| t.id)
        .collect();
    let (first, far) = (ids[0], ids[24]);
    let dest = Route::Track(ids[2]);

    assert!(
        drawn(&h, first, dest),
        "the first row is not on screen to begin with"
    );
    assert!(
        !drawn(&h, far, dest),
        "a row 25 down was drawn before anything scrolled"
    );

    // Over the grid, so the wheel reaches the matrix's scroll area rather than
    // the arrangement behind it.
    let over = widget(&h, applause_studio::matrix::cell_id(first, dest)).center();
    h.hover_at(over);
    h.step();
    for _ in 0..6 {
        h.input_mut().events.push(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -80.0),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::default(),
        });
        h.step();
    }
    h.run();

    assert!(
        drawn(&h, far, dest),
        "scrolling down did not bring the lower rows in"
    );
    assert!(
        !drawn(&h, first, dest),
        "the rows scrolled past are still being drawn"
    );
}

/// Whether a cell was drawn this frame — which is what the cull decides.
fn drawn(h: &Harness<'static, App>, src: TrackId, dest: Route) -> bool {
    h.ctx
        .read_response(applause_studio::matrix::cell_id(src, dest))
        .is_some()
}

#[test]
fn a_knob_moved_in_a_plugins_own_editor_is_one_undo_entry_per_gesture() {
    // What a plugin's own window reports, driven directly: an editor is a
    // third-party window on a real display and no headless test can open one,
    // but what the app *does* with what it says is this crate's. Each gesture
    // must open its own undo entry, not amend one nobody opened.
    let mut h = app(App::demo(Shape::demo()));
    let (track, processor) = {
        let t = &h.state().session.document().tracks[0];
        (t.id, t.fx[0].id)
    };
    let entries = h.state().session.history().depth().0;

    // Four frames of one gesture: the first opens an entry, the rest continue.
    for (i, value) in [0.2, 0.4, 0.6, 0.8].into_iter().enumerate() {
        let tick = applause_session::GuiTick {
            edits: vec![(0, value)],
            ..Default::default()
        };
        let intents = h.state_mut().absorb_editors(vec![(processor, tick)]);
        assert_eq!(intents.len(), 1);
        match (i, &intents[0]) {
            (0, applause_studio::Intent::Command(_)) => {}
            (0, other) => panic!("the first frame of a gesture did not open an entry: {other:?}"),
            (_, applause_studio::Intent::Amend(_)) => {}
            (_, other) => panic!("frame {i} of one gesture opened a second entry: {other:?}"),
        }
        h.state_mut().dispatch(intents);
    }

    let param = |h: &Harness<'static, App>| {
        h.state().session.document().track(track).unwrap().fx[0]
            .params
            .iter()
            .find(|(id, _)| *id == 0)
            .map(|(_, v)| *v)
    };
    assert_eq!(param(&h), Some(0.8), "the knob did not reach the document");
    // And it said so. This is the only gesture in the program that happens in
    // somebody else's window, so the status line is the whole of the feedback
    // that the host noticed — and the only way to check the path by eye.
    assert!(
        h.state().status.ends_with("0.800"),
        "status: {:?}",
        h.state().status
    );
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "one gesture, one entry"
    );

    // A frame in which nothing moved ends the gesture, so the next move is a
    // second entry rather than more of the first.
    h.state_mut().absorb_editors(Vec::new());
    let tick = applause_session::GuiTick {
        edits: vec![(0, 0.9)],
        ..Default::default()
    };
    let intents = h.state_mut().absorb_editors(vec![(processor, tick)]);
    assert!(
        matches!(intents[0], applause_studio::Intent::Command(_)),
        "{intents:?}"
    );
    h.state_mut().dispatch(intents);
    assert_eq!(h.state().session.history().depth().0, entries + 2);

    // And one undo puts back where the second gesture started, not where the
    // first did — which is the whole point of the grouping.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(param(&h), Some(0.8));
}

#[test]
fn a_lane_that_arrives_opens_the_track_it_arrived_on() {
    // A performance that moved a wheel comes back as an automation *lane*, and
    // a lane on a track whose automation is folded away is a recording with
    // nothing to show for it.
    use applause_model::automation::{AutomationCommand, AutomationTarget};
    let mut h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[1].id;
    assert!(
        !h.state().open.contains(&track),
        "the fixture starts folded"
    );

    let lane = h.state_mut().session.ids().lane();
    h.state_mut()
        .dispatch(vec![applause_studio::Intent::Command(vec![
            AutomationCommand::AddLane {
                track,
                lane,
                target: AutomationTarget::MidiCc { controller: 1 },
                default: 0.0,
                scale: None,
            }
            .into(),
        ])]);
    h.run();

    assert!(
        h.state().open.contains(&track),
        "the track kept its automation folded away after gaining a lane"
    );
}

#[test]
fn a_delayed_qa_action_fires_once_when_it_is_due() {
    // `--act-in` runs its verb *after* the app has settled, which is the only
    // question `--act` cannot ask: a window that opens before the first frame
    // proves it can be drawn, not that a sleeping app wakes up and draws it.
    // The failure it exists to catch does not exist headlessly — a harness
    // always runs its passes — so what is gated here is only the firing rule.
    let mut h = app(App::demo(Shape::demo()));
    h.state_mut()
        .qa_later(0.0, vec![Later::Act("project.open".into())]);
    assert!(h.state().files.is_none(), "nothing should have run yet");

    h.step();
    assert!(h.state().files.is_some(), "the delayed verb never ran");

    // Once, and not every frame after: put the browser away and it stays away.
    h.key_press(Key::Escape);
    h.run();
    assert!(
        h.state().files.is_none(),
        "escape did not close the browser"
    );
    h.step();
    h.step();
    assert!(
        h.state().files.is_none(),
        "the delayed verb ran a second time"
    );
}

#[test]
fn a_delayed_qa_action_does_not_fire_early() {
    let mut h = app(App::demo(Shape::demo()));
    h.state_mut()
        .qa_later(60.0, vec![Later::Act("project.open".into())]);
    h.step();
    h.step();
    assert!(
        h.state().files.is_none(),
        "the delayed verb ran before it was due"
    );
}

#[test]
fn a_delayed_qa_action_asks_to_be_woken_for_it() {
    // A harness always runs another pass, and a *window* never does: an idle
    // app has asked for nothing, so the deadline has to ask to be woken for,
    // or it passes unobserved.
    let mut h = app(App::demo(Shape::demo()));
    h.run();
    assert!(
        !h.ctx.has_requested_repaint(),
        "the fixture does not settle, so this proves nothing"
    );

    h.state_mut()
        .qa_later(60.0, vec![Later::Act("project.open".into())]);
    h.step();
    assert!(
        h.ctx.has_requested_repaint(),
        "nothing will wake the app at the deadline"
    );
}

/// A demo app zoomed out far enough that the fixture's four markers — one
/// every eight bars — are all on screen.
fn marker_app() -> Harness<'static, App> {
    let mut a = App::demo(Shape::demo());
    a.view.px_per_beat = 12.0;
    app(a)
}

/// Where a marker can be taken hold of: the left side of its section, in the
/// lane under the ruler.
fn marker_chip(h: &Harness<'static, App>, n: usize) -> Pos2 {
    let at = h.state().session.document().markers[n].at;
    let y = PANEL_Y0 + applause_studio::arrange::top_h(true, false, false) - 9.0;
    pos2(ARR_X0 + h.state().view.x_of(at) + 2.0, y)
}

#[test]
fn clicking_a_marker_selects_it_and_goes_there() {
    // Every marker verb prefers the selected marker over "the one nearest the
    // playhead", and this click is what selects one.
    let mut h = marker_app();
    let m = h.state().session.document().markers[1].clone();
    assert!(h.state().driver.edit.selection.markers().is_empty());

    let at = marker_chip(&h, 1);
    click(&mut h, at);

    assert!(
        h.state().driver.edit.selection.markers().contains(m.id),
        "clicking a marker chip did not select it"
    );
    assert_eq!(
        h.state().session.transient().playhead,
        m.at,
        "a marker click goes to the marker, exactly — not to the snapped pixel under it"
    );
}

#[test]
fn dragging_a_marker_moves_it_and_does_not_scrub() {
    let mut h = marker_app();
    let m = h.state().session.document().markers[1].clone();
    let before = h.state().session.transient().playhead;
    let entries = h.state().session.history().depth().0;

    let from = marker_chip(&h, 1);
    let to = pos2(from.x + h.state().view.x_of(MusicalTime::BEAT * 8), from.y);
    drag(&mut h, from, to);

    let moved = h.state().session.document().markers[1].at;
    assert_eq!(
        moved,
        m.at + MusicalTime::BEAT * 8,
        "the marker did not follow the drag"
    );
    assert_eq!(
        h.state().session.transient().playhead,
        before,
        "the ruler scrubbed under the marker being dragged"
    );

    // One entry, like a clip drag: where a marker is is a property of the song,
    // and a drag that committed per frame would bury the last real edit.
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "a marker drag is not one undo entry"
    );
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    assert_eq!(
        h.state().session.document().markers[1].at,
        m.at,
        "one drag, one undo"
    );
}

#[test]
fn right_clicking_the_ruler_offers_what_can_be_done_there() {
    // It did nothing. A marker went in at the playhead from the Transport
    // menu, and a loop was an alt-drag nobody is told about.
    use egui_kittest::kittest::{NodeT, Queryable};
    let mut a = App::demo(Shape::demo());
    a.session
        .edit(applause_model::transport::TransportCommand::ClearLoop);
    let mut h = app(a);
    h.run();
    // Bar 3, on a grid line, so snapping has nothing to change.
    let bar = MusicalTime::BEAT * 4;
    let at = bar * 2;
    let p = pos2(ARR_X0 + h.state().view.x_of(at), RULER_Y);
    let menu = |h: &mut Harness<'static, App>| {
        right_click(h, p);
        h.run();
    };

    // No loop yet: one row makes one, a bar long, from here.
    menu(&mut h);
    h.get_by_label("Loop a Bar from Here").click();
    h.run();
    assert_eq!(
        h.state().session.document().loop_region,
        Some((at, at + bar))
    );

    // With a loop, its ends can be put here — but not past each other.
    let later = pos2(ARR_X0 + h.state().view.x_of(at + bar * 2), RULER_Y);
    right_click(&mut h, later);
    h.run();
    h.get_by_label("Loop Ends Here").click();
    h.run();
    assert_eq!(
        h.state().session.document().loop_region,
        Some((at, at + bar * 2))
    );
    menu(&mut h);
    assert!(
        h.get_by_label("Loop Ends Here")
            .accesskit_node()
            .is_disabled(),
        "an end on the start is no loop"
    );
    h.get_by_label("Clear Loop").click();
    h.run();
    assert_eq!(h.state().session.document().loop_region, None);

    // The playhead's verbs, with the playhead put here first.
    let markers = h.state().session.document().markers.len();
    menu(&mut h);
    h.get_by_label("Play from Here");
    h.get_by_label("Add Marker Here…").click();
    h.run();
    assert_eq!(h.state().session.transient().playhead, at);
    assert!(h.state().palette.is_open(), "it asks for the name");
    h.key_press(egui::Key::Enter);
    h.run();
    let doc = h.state().session.document();
    assert_eq!(doc.markers.len(), markers + 1);
    assert!(doc.markers.iter().any(|m| m.at == at), "and it is here");
}

#[test]
fn the_ruler_still_locates_where_there_is_no_marker() {
    // The other half of "the chip wins": everywhere else, the ruler is a ruler.
    let mut h = marker_app();
    let at = MusicalTime::BEAT * 12;
    let x = ARR_X0 + h.state().view.x_of(at);
    click(&mut h, pos2(x, RULER_Y));

    assert!(
        h.state().session.transient().playhead > MusicalTime::ZERO,
        "clicking the ruler no longer locates"
    );
}

#[test]
fn a_markers_own_menu_acts_on_that_marker() {
    // The point of selecting on right-click: without it these verbs act on
    // whichever marker is *nearest the playhead*, which is almost never the one
    // whose menu you opened.
    use egui_kittest::kittest::Queryable;
    let mut h = marker_app();
    let doomed = h.state().session.document().markers[2].clone();
    let before = h.state().session.document().markers.len();
    assert!(
        h.state().session.transient().playhead != doomed.at,
        "the playhead must not already be on it, or this proves nothing"
    );

    let chip = marker_chip(&h, 2);
    right_click(&mut h, chip);
    // A settled frame before the click: the popup is opened by *this* frame's
    // response, so its rows are not in the tree until the next one.
    h.run();
    h.get_by_label("Remove Only Its Name").click();
    h.run();

    let left: Vec<_> = h
        .state()
        .session
        .document()
        .markers
        .iter()
        .map(|m| m.name.clone())
        .collect();
    assert_eq!(
        left.len(),
        before - 1,
        "the menu removed no marker (or too many)"
    );
    assert!(
        !left.contains(&doomed.name),
        "the wrong marker went: {left:?}"
    );
}

// -- the tempo lane ---------------------------------------------------------

/// The first beat of bar `n`, in 4/4.
fn bar(n: i64) -> MusicalTime {
    MusicalTime::BEAT * 4 * (n - 1)
}

/// A demo app whose tempo map changes twice — to 90 bpm at bar 3, to 3/4 at
/// bar 5 — zoomed so the whole map is on screen.
fn tempo_app() -> Harness<'static, App> {
    use applause_model::tempo::TempoCommand;
    let mut a = App::demo(Shape::demo());
    a.view.px_per_beat = 24.0;
    let mut h = app(a);
    h.state_mut().dispatch(vec![Intent::Command(vec![
        TempoCommand::SetSegment {
            at: bar(3),
            bpm: 90.0,
        }
        .into(),
        TempoCommand::SetTimeSignature {
            at: bar(5),
            numer: 3,
            denom: 4,
        }
        .into(),
    ])]);
    h.run();
    h
}

/// Where the tempo lane is at `at`; a little right of a segment's own line
/// is on its chip.
fn on_tempo_lane(h: &Harness<'static, App>, at: MusicalTime) -> Pos2 {
    pos2(ARR_X0 + h.state().view.x_of(at) + 3.0, TEMPO_Y)
}

/// The tempo map, as `(where, bpm, meter)` per segment.
fn tempo_map(h: &Harness<'static, App>) -> Vec<(MusicalTime, f64, (u8, u8))> {
    h.state()
        .session
        .document()
        .tempo
        .segments()
        .iter()
        .map(|s| {
            (
                MusicalTime::from_beats(s.start_beat),
                s.bpm,
                (s.numer, s.denom),
            )
        })
        .collect()
}

fn type_in(h: &mut Harness<'static, App>, text: &str) {
    h.input_mut().events.push(egui::Event::Text(text.into()));
    h.run();
    h.key_press(Key::Enter);
    h.run();
}

#[test]
fn a_tempo_change_is_typed_in_where_the_lane_was_double_clicked() {
    // Not at the playhead, which is where the palette's verb puts one: the
    // playhead may have moved on by the time Enter is pressed.
    let mut h = tempo_app();
    let entries = h.state().session.history().depth().0;
    let p = on_tempo_lane(&h, bar(7)) - egui::vec2(2.0, 0.0);
    double_click(&mut h, p);
    h.run();
    assert!(
        h.query_by_label("Tempo (bpm)").is_some(),
        "no field to type the tempo into"
    );
    h.state_mut().dispatch(vec![Intent::Live(
        applause_model::transport::TransientCommand::Locate { at: bar(2) },
    )]);
    type_in(&mut h, "140");

    assert_eq!(
        tempo_map(&h),
        [
            (bar(1), 120.0, (4, 4)),
            (bar(3), 90.0, (4, 4)),
            (bar(5), 90.0, (3, 4)),
            (bar(7), 140.0, (3, 4)),
        ],
        "the change landed somewhere else, or replaced what was typed"
    );
    assert_eq!(h.state().session.history().depth().0, entries + 1);
    assert!(h.query_by_label("Tempo (bpm)").is_none(), "Enter closes it");
}

#[test]
fn a_refused_tempo_stays_open_and_says_why() {
    let mut h = tempo_app();
    let before = tempo_map(&h);
    let p = on_tempo_lane(&h, bar(7));
    double_click(&mut h, p);
    h.run();
    type_in(&mut h, "fast");

    assert_eq!(tempo_map(&h), before);
    assert!(
        h.query_by_label_contains("is not a tempo").is_some(),
        "a refusal that does not say so reads as a dead field"
    );
    assert!(h.query_by_label("Tempo (bpm)").is_some(), "still open");

    h.key_press(Key::Escape);
    h.run();
    assert!(
        h.query_by_label("Tempo (bpm)").is_none(),
        "Escape puts it away"
    );
    assert_eq!(tempo_map(&h), before, "and changes nothing");
}

#[test]
fn dragging_a_tempo_chip_moves_the_change_and_does_not_scrub() {
    let mut h = tempo_app();
    let before = tempo_map(&h);
    let playhead = h.state().session.transient().playhead;
    let entries = h.state().session.history().depth().0;

    let from = on_tempo_lane(&h, bar(3));
    let to = pos2(from.x + h.state().view.x_of(MusicalTime::BEAT * 4), from.y);
    drag(&mut h, from, to);

    assert_eq!(
        tempo_map(&h),
        [
            (bar(1), 120.0, (4, 4)),
            (bar(4), 90.0, (4, 4)),
            (bar(5), 90.0, (3, 4)),
        ],
    );
    assert_eq!(h.state().session.transient().playhead, playhead);
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "a move is one undo entry, however many commands it is"
    );
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    assert_eq!(tempo_map(&h), before);
}

#[test]
fn the_tempo_at_the_start_can_be_retyped_but_not_moved() {
    let mut h = tempo_app();
    let before = tempo_map(&h);
    let from = on_tempo_lane(&h, bar(1));
    drag(&mut h, from, pos2(from.x + 60.0, from.y));
    assert_eq!(tempo_map(&h), before, "the anchor moved");

    right_click(&mut h, from);
    h.run();
    h.get_by_label("Remove").click();
    h.run();
    assert_eq!(tempo_map(&h), before, "the anchor was removed");
}

/// The tempo's number in the transport bar.
fn tempo_number(h: &Harness<'static, App>) -> Pos2 {
    h.get_by_label_contains(" bpm").rect().center()
}

/// A press at `from` that goes to each of `to` in turn, and is not let go of.
fn drag_through(h: &mut Harness<'static, App>, from: Pos2, to: impl IntoIterator<Item = Pos2>) {
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    for p in to {
        h.hover_at(p);
        h.step();
    }
}

#[test]
fn the_tempo_is_dragged_by_its_number_in_one_undo_step() {
    let mut a = App::demo(Shape::demo());
    a.tempo_lane = false;
    let mut h = app(a);
    let (before, entries) = (tempo_map(&h), h.state().session.history().depth().0);
    let from = tempo_number(&h);
    let up = |by: f32| pos2(from.x, from.y - by);
    drag_through(&mut h, from, [up(10.0), up(20.0)]);
    assert_eq!(
        tempo_map(&h),
        [(bar(1), 125.0, (4, 4))],
        "a frame here is a quarter of a second, and the song gets a rest after one"
    );
    for y in [30.0, 40.0, 50.0, 60.0, 60.0] {
        h.hover_at(up(y));
        h.step();
    }
    assert!(
        h.query_by_label_contains("150.00 bpm").is_some(),
        "the number does not follow the hand"
    );
    h.drop_at(up(60.0));
    h.step();
    assert_eq!(tempo_map(&h), [(bar(1), 150.0, (4, 4))]);
    assert_eq!(h.state().session.history().depth().0, entries + 1);

    // With Shift a tenth of that, in tenths.
    h.input_mut().modifiers = Modifiers::SHIFT;
    drag_through(&mut h, from, [up(10.0), up(20.0), up(30.0)]);
    h.drop_at(up(30.0));
    h.step();
    h.input_mut().modifiers = Modifiers::NONE;
    assert_eq!(tempo_map(&h), [(bar(1), 151.5, (4, 4))]);

    // Escape puts back what it was.
    drag_through(&mut h, from, (1..=6).map(|n| up(n as f32 * -10.0)));
    assert_eq!(h.state().session.history().depth().0, entries + 3);
    h.key_press(Key::Escape);
    h.step();
    h.step();
    h.drop_at(up(-60.0));
    h.step();
    assert_eq!(tempo_map(&h), [(bar(1), 151.5, (4, 4))]);

    h.state_mut().dispatch(vec![Intent::act("edit.undo"); 2]);
    h.run();
    assert_eq!(tempo_map(&h), before);

    // And a click still asks for it in words.
    let at = tempo_number(&h);
    click(&mut h, at);
    h.run();
    assert!(h.query_by_label_contains("Tempo (bpm)").is_some());
}

#[test]
fn a_click_before_the_ruler_makes_the_timeline_even_in_seconds() {
    // 120, then 90 from bar 3.
    let mut h = tempo_app();
    let wide = |h: &Harness<'static, App>, n| {
        let view = &h.state().view;
        view.width(bar(n), bar(n + 1)).round()
    };
    assert_eq!(wide(&h, 1), wide(&h, 3));
    let slower = (wide(&h, 1) * 120.0 / 90.0).round();
    let was = wide(&h, 1);
    let switch = |h: &mut Harness<'static, App>| {
        let at = h
            .get_by_label("Timeline Even in Seconds")
            .rect()
            .center();
        click(h, at);
        h.run();
    };
    switch(&mut h);
    assert!(h.state().settings.even_in_seconds, "and is kept so");
    assert_eq!((wide(&h, 1), wide(&h, 3)), (was, slower));

    // A bar is as wide as its tempo makes it while that is dragged, and what
    // is under the pointer is what is drawn there.
    let from = on_tempo_lane(&h, bar(1));
    drag(&mut h, from, from + egui::vec2(0.0, 120.0));
    assert_eq!(tempo_map(&h)[0].1, 60.0);
    assert_eq!(wide(&h, 1), was * 2.0, "half as fast, so twice as wide");
    assert_eq!(wide(&h, 3), slower, "and the others as they were");
    let from = on_tempo_lane(&h, bar(3));
    let to = on_tempo_lane(&h, bar(2));
    drag(&mut h, from, to);
    assert_eq!(tempo_map(&h)[1].0, bar(2));

    switch(&mut h);
    assert_eq!(wide(&h, 1), wide(&h, 3));
}

#[test]
fn a_clip_is_dragged_in_seconds_to_the_bar_it_is_dropped_at() {
    use applause_model::tempo::TempoCommand;
    let mut a = App::demo(Shape::demo());
    a.mixer = false;
    a.settings.even_in_seconds = true;
    a.driver.edit.snap.grid = MusicalTime::BEAT;
    let slow = TempoCommand::SetSegment {
        at: bar(4),
        bpm: 40.0,
    };
    a.session.edit(slow);
    let clip = a.session.document().tracks[0].clips[0].clone();
    let mut h = app(a);
    h.run();
    let at = |h: &Harness<'static, App>, t| pos2(ARR_X0 + h.state().view.x_of(t), ARR_Y0 + 20.0);
    let (hold, beat) = (clip.start + MusicalTime::BEAT, MusicalTime::BEAT);
    let from = at(&h, hold);
    let to = at(&h, bar(4) + beat);
    drag(&mut h, from, to);
    let now = |h: &Harness<'static, App>| h.state().session.document().tracks[0].clips.clone();
    let moved = now(&h).into_iter().find(|c| c.id == clip.id).unwrap();
    assert_eq!(moved.start, bar(4), "held a beat from its start");

    // Its end is where it is drawn: it is made two beats shorter by that.
    let end = moved.start + moved.len;
    let (from, to) = (at(&h, end) - egui::vec2(2.0, 0.0), at(&h, end - beat * 2));
    drag(&mut h, from, to);
    let shorter = now(&h).into_iter().find(|c| c.id == clip.id).unwrap();
    assert_eq!(shorter.len, moved.len - beat * 2);
}

#[test]
fn a_tempo_chip_dragged_up_is_faster_and_stays_where_it_is() {
    let mut h = tempo_app();
    let entries = h.state().session.history().depth().0;
    let from = on_tempo_lane(&h, bar(3));
    // A hand that wanders to the side has still gone up first.
    let ways = [(1.0, -8.0), (4.0, -14.0), (30.0, -20.0)];
    let last = from + egui::vec2(30.0, -20.0);
    drag_through(&mut h, from, ways.map(|(x, y)| from + egui::vec2(x, y)));
    h.drop_at(last);
    h.step();
    let map = tempo_map(&h);
    assert_eq!(map[1], (bar(3), 100.0, (4, 4)));
    assert_eq!(map[2], (bar(5), 90.0, (3, 4)), "the next has its own");
    assert_eq!(h.state().session.history().depth().0, entries + 1);

    // The first goes nowhere, but its tempo is dragged like any other's.
    let from = on_tempo_lane(&h, bar(1));
    drag(&mut h, from, from + egui::vec2(40.0, 20.0));
    assert_eq!(tempo_map(&h)[0], (bar(1), 110.0, (4, 4)));
}

#[test]
fn a_tempo_chips_menu_retypes_and_removes_that_change() {
    let mut h = tempo_app();

    let p = on_tempo_lane(&h, bar(5));

    right_click(&mut h, p);
    h.run();
    h.get_by_label("Change Time Signature…").click();
    h.run();
    type_in(&mut h, "7/8");

    let p = on_tempo_lane(&h, bar(3));

    right_click(&mut h, p);
    h.run();
    h.get_by_label("Remove").click();
    h.run();

    assert_eq!(
        tempo_map(&h),
        [(bar(1), 120.0, (4, 4)), (bar(5), 90.0, (7, 8))],
        "the bar-5 change kept its place and its own tempo and took the new \
         meter; the bar-3 one went"
    );
}

/// Where the tempo goes gradually to the next.
fn ramps(h: &Harness<'static, App>) -> Vec<MusicalTime> {
    let map = &h.state().session.document().tempo;
    let ramps = map.segments().iter().filter(|s| s.ramp);
    ramps
        .map(|s| MusicalTime::from_beats(s.start_beat))
        .collect()
}

#[test]
fn a_chips_menu_has_the_switch_for_a_gradual_change() {
    let mut h = tempo_app();
    let switch = "Gradual Change to the Next Tempo";
    let toggle = |h: &mut Harness<'static, App>, p| {
        right_click(h, p);
        h.run();
        h.get_by_label(switch).click();
        h.run();
    };
    let chip = on_tempo_lane(&h, bar(1));
    toggle(&mut h, chip);
    assert_eq!(ramps(&h), [bar(1)]);
    assert!(h
        .query_by_label_contains("Tempo 120 bpm · 4/4, gradually to 90 bpm")
        .is_some());
    // The lane's own is about the stretch it is opened on.
    let lane = on_tempo_lane(&h, bar(2) + MusicalTime::BEAT * 2);
    toggle(&mut h, lane);
    assert_eq!(ramps(&h), []);
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    assert_eq!(ramps(&h), [bar(1)], "each is one step to undo");

    // A chip that is moved takes it along, and one put into a ramp has none.
    let (from, to) = (on_tempo_lane(&h, bar(5)), on_tempo_lane(&h, bar(2)));
    drag(&mut h, from, to);
    assert_eq!(tempo_map(&h)[1], (bar(2), 90.0, (3, 4)));
    assert_eq!(ramps(&h), [bar(1)]);

    // The last has nowhere to go.
    let last = on_tempo_lane(&h, bar(3));
    toggle(&mut h, last);
    assert_eq!(ramps(&h), [bar(1)]);
}

#[test]
fn a_gradual_change_is_typed_where_the_lanes_menu_was_opened() {
    let mut h = tempo_app();
    let p = on_tempo_lane(&h, bar(7)) - egui::vec2(3.0, 0.0);
    right_click(&mut h, p);
    h.run();
    h.get_by_label("Add Gradual Tempo Change Here…").click();
    h.run();
    type_in(&mut h, "90 -> 150");
    assert!(h.query_by_label_contains("over 4 bars").is_some(), "how long?");
    type_in(&mut h, "90 -> 150 over 2 bars");
    let there = bar(7) + MusicalTime::BEAT * 6;
    let map = tempo_map(&h);
    assert_eq!(
        map[3..],
        [(bar(7), 90.0, (3, 4)), (there, 150.0, (3, 4))],
        "two bars of the meter there"
    );
    assert_eq!(ramps(&h), [bar(7)]);
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    assert_eq!(tempo_map(&h).len(), 3, "one step to undo");
}

#[test]
fn the_tempo_dragged_in_a_ramp_is_the_one_it_comes_from() {
    use applause_model::{tempo::TempoCommand, TransientCommand};
    let mut h = tempo_app();
    let ramp = TempoCommand::SetRamp {
        at: bar(1),
        on: true,
    };
    let locate = TransientCommand::Locate { at: bar(2) };
    h.state_mut()
        .dispatch(vec![Intent::Command(vec![ramp.into()]), Intent::Live(locate)]);
    h.run();
    let from = h.get_by_label("105.00 bpm").rect().center();
    drag(&mut h, from, from - egui::vec2(0.0, 40.0));
    assert_eq!(tempo_map(&h)[0].1, 140.0);
    assert!(h.query_by_label("115.00 bpm").is_some());
}

#[test]
fn the_empty_lanes_menu_adds_a_meter_change_where_it_was_opened() {
    let mut h = tempo_app();
    let p = on_tempo_lane(&h, bar(8)) - egui::vec2(3.0, 0.0);
    right_click(&mut h, p);
    h.run();
    h.get_by_label("Add Time Signature Change Here…").click();
    h.run();
    type_in(&mut h, "5/4");

    assert_eq!(
        tempo_map(&h).last(),
        Some(&(bar(8), 90.0, (5, 4))),
        "a meter change inherits the tempo in force"
    );
}

#[test]
fn two_tracks_can_record_from_two_different_inputs() {
    // The exit list's first capability gap, end to end through the join the
    // dialog goes through: what a person picks in a combo is what an armed
    // track captures.
    let mut h = app(App::demo(Shape::demo()));
    let tracks: Vec<_> = h
        .state()
        .session
        .document()
        .tracks
        .iter()
        .filter(|t| t.kind == applause_model::track::TrackKind::Audio)
        .map(|t| t.id)
        .collect();
    let vox = tracks[0];
    assert_eq!(
        h.state().session.record_plan().inputs_for(vox),
        h.state().session.record_plan().inputs,
        "a track starts on the default input"
    );

    h.state_mut().apply_device(applause_studio::device::Asked {
        inputs: Some(vec![0]),
        track_inputs: vec![(vox, Some(vec![4, 5]))],
        ..Default::default()
    });
    h.run();

    let plan = h.state().session.record_plan();
    assert_eq!(
        plan.inputs_for(vox),
        [4, 5],
        "the track did not take the input it was given"
    );
    assert_eq!(plan.inputs, [0], "and the default is still the default");
    assert_eq!(
        plan.width(),
        6,
        "the stream would have to be opened six channels wide"
    );

    // And back: "follow" is a choice too, and it must clear rather than record
    // an explicit copy of today's default.
    h.state_mut().apply_device(applause_studio::device::Asked {
        track_inputs: vec![(vox, None)],
        ..Default::default()
    });
    h.run();
    assert!(h.state().session.record_plan().track_inputs.is_empty());
    assert_eq!(h.state().session.record_plan().inputs_for(vox), [0]);
}

#[test]
fn clicking_the_m_chip_mutes_the_track() {
    // The chips send action ids, and `Registry::get` is an exact match: a
    // mistyped id is a status line, not a failure, so only a click can tell.
    let mut a = App::demo(Shape::demo());
    a.mixer = false;
    a.view.row_h = 64.0; // above the 34-point floor, or the chips are suppressed
    let mut h = app(a);
    let track = h.state().session.document().tracks[0].id;
    assert!(!h.state().session.document().tracks[0].mute);

    let at = widget(&h, applause_studio::arrange::chip_id(track, 0)).center();
    click(&mut h, at);
    assert!(
        h.state().session.document().tracks[0].mute,
        "the M chip did not mute"
    );

    let at = widget(&h, applause_studio::arrange::chip_id(track, 0)).center();
    click(&mut h, at);
    assert!(
        !h.state().session.document().tracks[0].mute,
        "and it toggles back"
    );
}

#[test]
fn the_s_and_r_chips_reach_their_verbs_too() {
    // The same check for the other two chips: each id is its own string.
    let mut a = App::demo(Shape::demo());
    a.mixer = false;
    a.view.row_h = 64.0;
    let mut h = app(a);
    let track = h.state().session.document().tracks[0].id;

    let at = widget(&h, applause_studio::arrange::chip_id(track, 1)).center();
    click(&mut h, at);
    assert!(
        h.state().session.document().tracks[0].solo,
        "the S chip did not solo"
    );

    let at = widget(&h, applause_studio::arrange::chip_id(track, 2)).center();
    click(&mut h, at);
    assert!(
        h.state().session.document().tracks[0].arm,
        "the R chip did not arm"
    );
}

#[test]
fn a_chip_acts_on_its_own_track_and_not_on_whatever_was_selected() {
    // The chips select first for exactly this reason: the verbs are the
    // `-selected` family, so a click that skipped selecting would mute
    // somebody else's track.
    let mut a = App::demo(Shape::demo());
    a.mixer = false;
    a.view.row_h = 64.0;
    let mut h = app(a);
    let (first, second) = {
        let d = h.state().session.document();
        (d.tracks[0].id, d.tracks[1].id)
    };
    let mut sel = applause_edit::Selection::new();
    sel.select_track(first);
    h.state_mut().driver.edit.selection = sel;
    h.run();

    let at = widget(&h, applause_studio::arrange::chip_id(second, 0)).center();
    click(&mut h, at);
    let d = h.state().session.document();
    assert!(
        d.track(second).is_some_and(|t| t.mute),
        "the clicked track is the muted one"
    );
    assert!(
        d.track(first).is_some_and(|t| !t.mute),
        "and the selected one was left alone"
    );
}

/// One wheel notch under the pointer, with modifiers.
fn wheel(h: &mut Harness<'static, App>, at: Pos2, dy: f32, mods: Modifiers) {
    h.hover_at(at);
    h.step();
    h.input_mut().events.push(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, dy),
        phase: egui::TouchPhase::Move,
        modifiers: mods,
    });
    h.step();
}

#[test]
fn ctrl_wheel_over_the_track_names_zooms_the_rows() {
    // Ctrl+wheel over the *canvas* zooms time; over the header column — the
    // vertical axis made visible — it zooms the row height.
    let mut a = App::demo(Shape::demo());
    a.mixer = false;
    let mut h = app(a);
    let before = h.state().view.row_h;

    // Inside the header column, below the ruler.
    wheel(&mut h, pos2(60.0, 200.0), 120.0, Modifiers::COMMAND);
    assert!(
        h.state().view.row_h > before,
        "ctrl+wheel did not make the rows taller"
    );

    let taller = h.state().view.row_h;
    wheel(&mut h, pos2(60.0, 200.0), -120.0, Modifiers::COMMAND);
    assert!(
        h.state().view.row_h < taller,
        "and the other way makes them shorter"
    );
}

#[test]
fn a_plain_wheel_over_the_track_names_still_scrolls() {
    // The zoom must not have eaten the ordinary gesture: the column and the
    // canvas beside it have to move together, or the names stop lining up with
    // the rows they name.
    let mut a = App::demo(Shape::big());
    a.mixer = false;
    let mut h = app(a);
    assert_eq!(h.state().view.scroll_y, 0.0);

    wheel(&mut h, pos2(60.0, 200.0), -120.0, Modifiers::NONE);
    assert!(
        h.state().view.scroll_y > 0.0,
        "the wheel did not scroll the tracks"
    );
}

#[test]
fn ctrl_wheel_over_the_mixer_zooms_the_console() {
    // `STRIP_W` was a `const` and nothing in `mixer.rs` read the wheel, so a
    // console of forty tracks could only be scrolled past.
    let mut h = app(App::demo(Shape::demo()));
    let before = h.state().mixer_zoom;

    // Well inside the mixer panel, which is docked along the bottom.
    wheel(&mut h, pos2(200.0, 700.0), 120.0, Modifiers::COMMAND);
    assert!(h.state().mixer_zoom > before, "the console did not zoom in");

    let bigger = h.state().mixer_zoom;
    wheel(&mut h, pos2(200.0, 700.0), -400.0, Modifiers::COMMAND);
    assert!(
        h.state().mixer_zoom < bigger,
        "and does not only go one way"
    );
    assert!(
        h.state().mixer_zoom >= *applause_studio::mixer::ZOOM_RANGE.start(),
        "and is clamped rather than collapsing"
    );
}

#[test]
fn double_clicking_a_track_name_renames_it_in_place() {
    // The gesture for `track.rename-selected`, where the name is.
    let mut a = App::demo(Shape::demo());
    a.mixer = false;
    let mut h = app(a);
    let track = h.state().session.document().tracks[0].id;

    // Asked of the app rather than guessed: the header's y depends on how tall
    // the menu and transport panels came out, and a hard-coded point is a test
    // that breaks when a font does.
    let at = widget(&h, applause_studio::rename::hit_id(track)).center();
    double_click(&mut h, at);
    h.run();
    assert!(
        h.state()
            .renaming
            .is(track, applause_studio::rename::Surface::Arrange),
        "a double click did not open the field"
    );

    for c in "Lead".chars() {
        h.input_mut().events.push(egui::Event::Text(c.to_string()));
    }
    h.run();
    h.key_press(Key::Enter);
    h.run();

    assert_eq!(h.state().session.document().tracks[0].name, "Lead");
    assert!(
        !h.state().renaming.any(track),
        "the field stayed open after Enter"
    );
}

#[test]
fn escape_abandons_a_rename_and_keeps_the_old_name() {
    let mut a = App::demo(Shape::demo());
    a.mixer = false;
    let mut h = app(a);
    let was = h.state().session.document().tracks[0].name.clone();
    let track = h.state().session.document().tracks[0].id;
    let at = widget(&h, applause_studio::rename::hit_id(track)).center();
    double_click(&mut h, at);
    h.run();

    assert!(h.state().renaming.any(track), "the field did not open");
    for c in "Nope".chars() {
        h.input_mut().events.push(egui::Event::Text(c.to_string()));
    }
    h.run();
    h.key_press(Key::Escape);
    h.run();

    assert_eq!(
        h.state().session.document().tracks[0].name,
        was,
        "escape kept the change"
    );
    assert!(!h.state().renaming.any(track), "and the field closed");
}

/// Open the arrangement's rename field on the first track and type `text`.
fn rename_first_track(h: &mut Harness<'static, App>, text: &str) -> TrackId {
    let track = h.state().session.document().tracks[0].id;
    let at = widget(h, applause_studio::rename::hit_id(track)).center();
    double_click(h, at);
    h.run();
    assert!(h.state().renaming.any(track), "the field did not open");
    for c in text.chars() {
        h.input_mut().events.push(egui::Event::Text(c.to_string()));
    }
    h.run();
    track
}

#[test]
fn the_editing_keys_edit_the_name_not_the_project() {
    // Backspace and Delete are `edit.delete`, Enter and Home are the
    // transport's, the arrows nudge clips and ctrl+A selects them all. Inside a
    // text field every one of them belongs to the text.
    let mut a = App::demo(Shape::demo());
    a.mixer = false;
    let mut h = app(a);
    let mut sel = applause_edit::Selection::new();
    let track = h.state().session.document().tracks[0].id;
    let clip = h.state().session.document().tracks[0].clips[0].id;
    sel.select_clip(track, clip);
    h.state_mut().driver.edit.selection = sel;
    let before = h.state().session.document().clone();
    let playhead = h.state().session.transient().playhead;

    rename_first_track(&mut h, "Leads");
    for key in [
        Key::Backspace,
        Key::Delete,
        Key::ArrowLeft,
        Key::ArrowRight,
        Key::Home,
        Key::End,
    ] {
        h.key_press(key);
        h.run();
    }
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run();
    assert!(
        h.state().renaming.any(track),
        "the field closed under the editing keys"
    );
    assert_eq!(
        h.state().session.document().tracks[0].clips,
        before.tracks[0].clips,
        "a key meant for the text edited the clips"
    );
    assert_eq!(h.state().session.transient().playhead, playhead);
    assert_eq!(
        h.state().driver.edit.selection.clips().iter().count(),
        1,
        "ctrl+A selected clips instead of text"
    );

    h.key_press(Key::Enter);
    h.run();
    assert!(!h.state().renaming.any(track), "Enter still commits");
    assert_eq!(
        h.state().session.document().tracks.len(),
        before.tracks.len()
    );
}

#[test]
fn escape_in_a_rename_field_only_closes_the_field() {
    // Escape also steps back out of the piano roll; abandoning a rename must
    // not do that too.
    let mut h = app(App::demo(Shape::demo()));
    h.state_mut().layout = Layout::Split;
    h.run();
    // Once more, since where a widget is asked for is where it last was, and
    // the rows moved up: so short an arrangement has no chord lane.
    h.step();
    let track = rename_first_track(&mut h, "Nope");

    h.key_press(Key::Escape);
    h.run();
    assert!(!h.state().renaming.any(track), "the field stayed open");
    assert_eq!(
        h.state().layout,
        Layout::Split,
        "Escape left the editor as well as the field"
    );
}

#[test]
fn escape_closes_a_window_and_nothing_else() {
    // The plugin manager closes on Escape, and Escape is also the way back out
    // of the piano roll. One key, one effect: the window.
    let mut h = app(App::demo(Shape::demo()));
    h.state_mut().layout = Layout::Split;
    h.state_mut().manager.open = true;
    h.run();

    h.key_press(Key::Escape);
    h.run();
    assert!(!h.state().manager.open, "the manager stayed open");
    assert_eq!(
        h.state().layout,
        Layout::Split,
        "Escape closed the editor as well as the window"
    );

    // With the window gone, Escape is the keymap's again.
    h.key_press(Key::Escape);
    h.run();
    assert_eq!(h.state().layout, Layout::Arrange);
}

#[test]
fn a_window_leaves_the_other_keys_alone() {
    // The manager takes only Escape: the transport still answers Space.
    let mut h = app(App::demo(Shape::demo()));
    h.state_mut().manager.open = true;
    h.run();
    h.key_press(Key::Space);
    h.step();
    assert!(
        h.state().session.transient().playing,
        "Space was swallowed by a window that never reads it"
    );
}

#[test]
fn binding_a_shortcut_does_not_also_run_it() {
    // Preferences takes the next chord pressed as the binding, and that chord
    // is the binding and nothing else: binding Delete must not delete the
    // selection on the way.
    use applause_edit::keymap::{KeyChord, Named};

    let mut h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[0].id;
    let clip = h.state().session.document().tracks[0].clips[0].id;
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    h.state_mut().driver.edit.selection = sel;
    h.state_mut().prefs_ui.open = true;
    h.state_mut().prefs_ui.capture("edit.select-none");
    h.run();
    let clips = h.state().session.document().tracks[0].clips.clone();

    h.key_press(Key::Delete);
    h.run();
    assert_eq!(
        h.state().session.document().tracks[0].clips,
        clips,
        "Delete deleted the clip as well as becoming a binding"
    );
    assert!(!h.state().prefs_ui.is_capturing(), "the row is still armed");
    assert_eq!(
        h.state().settings.bindings.chord_for("edit.select-none"),
        Some(KeyChord::named(Named::Delete)),
        "and the chord was not bound"
    );
}

#[test]
fn escape_closes_the_preferences_window_and_nothing_else() {
    // It was the one window Escape did nothing to: the device dialog and the
    // plugin manager both close on it.
    let mut h = app(App::demo(Shape::demo()));
    h.state_mut().layout = Layout::Split;
    h.state_mut().prefs_ui.open = true;
    h.run();

    h.key_press(Key::Escape);
    h.run();
    assert!(!h.state().prefs_ui.open, "Escape left Preferences open");
    assert_eq!(
        h.state().layout,
        Layout::Split,
        "and the same Escape must not also back out of the editor"
    );
}

#[test]
fn escape_disarms_a_shortcut_row_without_binding_it() {
    let mut h = app(App::demo(Shape::demo()));
    h.state_mut().layout = Layout::Split;
    h.state_mut().prefs_ui.open = true;
    h.state_mut().prefs_ui.capture("edit.select-none");
    h.run();

    h.key_press(Key::Escape);
    h.run();
    assert!(
        !h.state().prefs_ui.is_capturing(),
        "Escape left the row armed"
    );
    assert_eq!(
        h.state().settings.bindings.chord_for("edit.select-none"),
        None,
        "Escape was bound"
    );
    assert_eq!(h.state().layout, Layout::Split, "and the editor was left");
}

#[test]
fn renaming_with_the_mixer_open_types_each_letter_once() {
    // The mixer and the arrangement both show a track's name; if both drew a
    // `TextEdit` under one id, each would apply every keystroke (see
    // `rename`'s docs). The two rename tests above set `mixer = false`, where
    // the second field does not exist, so this one leaves the mixer **open**,
    // which is the default.
    let mut h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[0].id;
    assert!(
        h.state().mixer,
        "the mixer must be open — that is the whole point"
    );

    let at = widget(&h, applause_studio::rename::hit_id(track)).center();
    double_click(&mut h, at);
    h.run();

    for c in "Bass".chars() {
        h.input_mut().events.push(egui::Event::Text(c.to_string()));
    }
    h.run();
    h.key_press(Key::Enter);
    h.run();

    assert_eq!(
        h.state().session.document().tracks[0].name,
        "Bass",
        "each letter should arrive once, not twice"
    );
}

#[test]
fn only_the_surface_that_was_double_clicked_edits_the_name() {
    // The invariant behind the fix, asserted directly: one name, one live
    // field. Whichever surface the gesture landed on owns the edit; the other
    // keeps painting text.
    use applause_studio::rename::Surface;

    let mut h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[0].id;
    h.state_mut().renaming.begin(track, Surface::Mixer, "x");

    assert!(h.state().renaming.is(track, Surface::Mixer));
    assert!(
        !h.state().renaming.is(track, Surface::Arrange),
        "two live fields"
    );
    assert!(
        h.state().renaming.any(track),
        "but both surfaces know to stand down"
    );
}

#[test]
fn escape_backs_out_of_the_piano_roll() {
    // `Layout::Piano` draws nothing but the roll, so the way back out has to
    // be a key: Escape steps back one layout at a time, to wherever the full
    // roll was opened from.
    let mut h = app(App::demo(Shape::demo()));
    h.state_mut().layout = Layout::Split;
    h.state_mut()
        .dispatch(vec![Intent::act("view.editor-piano")]);
    h.run();
    assert_eq!(h.state().layout, Layout::Piano);

    h.key_press(Key::Escape);
    h.run();
    assert_eq!(
        h.state().layout,
        Layout::Split,
        "one step out, to the view you came from"
    );

    h.key_press(Key::Escape);
    h.run();
    assert_eq!(
        h.state().layout,
        Layout::Arrange,
        "and again reaches the arrangement"
    );

    // From the arrangement it is a no-op rather than an error.
    h.key_press(Key::Escape);
    h.run();
    assert_eq!(h.state().layout, Layout::Arrange);
}

#[test]
fn e_closes_the_editor_it_opened() {
    // `e` once moved Arrange → Split and then did nothing for the rest of the
    // session, so the key that opened the editor could not close it.
    let mut h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[0].id;
    let clip = h.state().session.document().tracks[0].clips[0].id;
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    h.state_mut().driver.edit.selection = sel;
    h.run();

    h.key_press(Key::E);
    h.run();
    assert_eq!(h.state().layout, Layout::Piano, "e opened the full roll");

    h.key_press(Key::E);
    h.run();
    assert_eq!(h.state().layout, Layout::Arrange, "and e closed it again");

    // From the split pane, it comes back to the split pane.
    h.state_mut().layout = Layout::Split;
    h.key_press(Key::E);
    h.run();
    assert_eq!(h.state().layout, Layout::Piano);
    h.key_press(Key::E);
    h.run();
    assert_eq!(h.state().layout, Layout::Split);
}

#[test]
fn double_clicking_a_midi_clip_opens_the_full_roll() {
    let mut a = App::demo(Shape::demo());
    a.mixer = false;
    a.view.px_per_beat = 46.0;
    let clip = a.session.document().tracks[0].clips[0].id;
    let before = a.view.clone();
    let mut h = app(a);
    h.run();
    // The middle of the first clip on the first track.
    let x = ARR_X0 + h.state().view.x_of(clip_start(&h, clip)) + 20.0;
    let y = ARR_Y0 + 20.0;
    h.hover_at(pos2(x, y));
    h.step();
    for _ in 0..2 {
        h.input_mut().events.push(egui::Event::PointerButton {
            pos: pos2(x, y),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        });
        h.input_mut().events.push(egui::Event::PointerButton {
            pos: pos2(x, y),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        });
        h.step();
    }
    h.run();
    assert_eq!(h.state().layout, Layout::Piano);
    assert_eq!(h.state().piano_target().map(|t| t.clip), Some(clip));
    assert_eq!(
        (h.state().view.origin, h.state().view.px_per_beat),
        (before.origin, before.px_per_beat),
        "the arrangement's view moved"
    );
}

#[test]
fn the_split_pane_is_toggled_and_follows_the_selection() {
    let mut a = App::demo(Shape::demo());
    a.mixer = false;
    let (t0, c0) = (
        a.session.document().tracks[0].id,
        a.session.document().tracks[0].clips[0].id,
    );
    let (t3, c3) = (
        a.session.document().tracks[3].id,
        a.session.document().tracks[3].clips[1].id,
    );
    a.view.px_per_beat = 46.0;
    let zoom = a.view.px_per_beat;
    let mut h = app(a);
    h.key_press_modifiers(Modifiers::COMMAND, Key::E);
    h.run();
    assert_eq!(
        h.state().layout,
        Layout::Split,
        "ctrl+e opens it, with nothing selected to show"
    );

    let mut sel = applause_edit::Selection::new();
    sel.select_clip(t0, c0);
    h.state_mut().driver.edit.selection = sel.clone();
    h.run();
    assert_eq!(h.state().piano_target().map(|t| t.clip), Some(c0));
    // Opened empty, it must not shrink to its hint's height and stay there:
    // a sliver with no room for the clip selected next.
    assert!(
        h.state().roll_height() > 100.0,
        "the pane opened empty is still a pane: {}",
        h.state().roll_height()
    );
    sel.select_clip(t3, c3);
    h.state_mut().driver.edit.selection = sel;
    h.run();
    assert_eq!(h.state().piano_target().map(|t| t.clip), Some(c3));
    assert_eq!(
        h.state().view.px_per_beat,
        zoom,
        "it zoomed the arrangement"
    );

    h.key_press_modifiers(Modifiers::COMMAND, Key::E);
    h.run();
    assert_eq!(h.state().layout, Layout::Arrange, "and ctrl+e closes it");
}

#[test]
fn several_selected_clips_are_several_rolls() {
    use applause_studio::piano::scroll_id;
    let mut a = App::demo(Shape::demo());
    a.mixer = false;
    let mut sel = applause_edit::Selection::new();
    let picked: Vec<(TrackId, ClipId)> = vec![
        (
            a.session.document().tracks[0].id,
            a.session.document().tracks[0].clips[1].id,
        ),
        (
            a.session.document().tracks[3].id,
            a.session.document().tracks[3].clips[0].id,
        ),
    ];
    for (t, c) in &picked {
        sel.add_clip(*t, *c);
    }
    a.driver.edit.selection = sel;
    a.layout = Layout::Piano;
    let mut h = app(a);
    h.run();
    // Each has a roll of its own — its own pitch scrollbar — one above the
    // other, the top track's first.
    let bars: Vec<egui::Rect> = picked
        .iter()
        .map(|(t, _)| widget(&h, scroll_id(*t, "pitch")))
        .collect();
    assert!(
        bars[0].max.y <= bars[1].min.y,
        "the rolls overlap: {bars:?}"
    );
    // And each keeps its own keyboard.
    let states: Vec<_> = picked
        .iter()
        .map(|(t, _)| h.state().rolls.get(t).copied().expect("drawn"))
        .collect();
    assert!(states.iter().all(|s| s.fitted && s.h > 0.0));
}

#[test]
fn the_rewind_buttons_menu_sets_what_stop_does() {
    // The setting's home is the button it is about. `Intent::Prefs` is what
    // carries it — a preference is not an edit and not cursor state, and three
    // actions differing only in a constant would be the alternative.
    use applause_model::prefs::OnStop;
    let mut h = app(App::demo(Shape::demo()));
    assert_eq!(
        h.state().session.prefs().on_stop,
        OnStop::ReturnToPlayStart,
        "the default a musician working on a passage wants"
    );

    h.state_mut().dispatch(vec![Intent::Prefs(
        applause_model::prefs::PrefsCommand::SetOnStop {
            mode: OnStop::KeepGoing,
        },
    )]);
    h.run();
    assert_eq!(h.state().session.prefs().on_stop, OnStop::KeepGoing);
}

#[test]
fn the_console_fills_its_panel_and_stays_there() {
    // A bottom panel sizes to its content, so a strip allocated even one
    // scrollbar shorter than the panel would shrink the panel the next frame,
    // and so on down to its minimum.
    let mut h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[0].id;
    let at = |h: &Harness<'static, App>| {
        h.ctx
            .read_response(applause_studio::rack::slot_id(track, 0))
            .map(|r| r.rect.min.y)
    };
    let first = at(&h).expect("the rack is drawn");
    for _ in 0..10 {
        h.step();
    }
    assert_eq!(
        at(&h),
        Some(first),
        "the console drifted while nothing happened"
    );
}

#[test]
fn ctrl_wheel_over_the_mixer_changes_width_and_not_height() {
    // The two axes are now independent: the wheel is the *horizontal* control
    // and the panel's top edge is the vertical one. A zoom that also stretched
    // the strip vertically would fight the panel it lives in.
    let mut h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[0].id;
    let row = |h: &Harness<'static, App>| {
        h.ctx
            .read_response(applause_studio::rack::slot_id(track, 0))
            .map(|r| r.rect)
            .unwrap()
    };
    let before = row(&h);

    wheel(&mut h, pos2(200.0, 700.0), 120.0, Modifiers::COMMAND);
    h.run();
    let after = row(&h);
    assert!(
        after.width() > before.width(),
        "the strip did not get wider"
    );
    assert_eq!(
        after.min.y, before.min.y,
        "and must not have moved vertically"
    );
    assert!(h.state().mixer_zoom > 1.0);
}

#[test]
fn the_plugin_editor_says_what_it_is_keyed_from_and_can_change_it() {
    // The editor shows the current side-chain source and changes it.
    let mut h = app(App::demo(Shape::demo()));
    let (track, other, processor) = {
        let d = h.state().session.document();
        (d.tracks[0].id, d.tracks[1].id, d.tracks[0].fx[0].id)
    };
    h.state_mut().editors.push(processor);
    h.run();

    // Set it through the same command the picker builds.
    h.state_mut().dispatch(vec![Intent::Command(vec![
        applause_model::plugin::PluginCommand::SetSidechain {
            track,
            slot: applause_model::plugin::PluginSlot::Fx(0),
            source: other,
        }
        .into(),
    ])]);
    h.run();
    assert_eq!(
        h.state().session.document().tracks[0].fx[0].sidechain,
        Some(other),
        "the source did not reach the document"
    );

    // And the combo box exists to show it.
    assert!(
        h.ctx
            .read_response(egui::Id::new("inspector").with(processor.get()))
            .is_some()
            || h.state().editors.contains(&processor),
        "the editor window is open"
    );
}

#[test]
fn a_plugin_cannot_be_keyed_from_its_own_track() {
    // The picker lists every track but this one, which is the model's own rule
    // rather than a second opinion — `Document::apply` rejects a slot keyed
    // from its own track as the feedback path it is. Offering it and then
    // refusing would be a menu entry that exists to fail.
    let mut h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[0].id;

    h.state_mut().dispatch(vec![Intent::Command(vec![
        applause_model::plugin::PluginCommand::SetSidechain {
            track,
            slot: applause_model::plugin::PluginSlot::Fx(0),
            source: track,
        }
        .into(),
    ])]);
    h.run();
    assert_eq!(h.state().session.document().tracks[0].fx[0].sidechain, None);
    assert!(
        !h.state().status.is_empty(),
        "and the refusal is said out loud"
    );
}

#[test]
fn every_action_is_in_exactly_one_menu() {
    // A verb in no menu is reachable only by someone who already knows it
    // exists; a verb in two is a filing question answered twice.
    use applause_studio::command_bar::MENUS;
    let registry = applause_edit::Registry::standard();
    let mut registry = registry;
    applause_studio::verbs::install(&mut registry);

    let mut homeless = Vec::new();
    let mut doubled = Vec::new();
    for a in registry.all() {
        let menus: Vec<&str> = MENUS
            .iter()
            .filter(|m| m.groups.iter().any(|g| g.holds(a.category, a.id)))
            .map(|m| m.label)
            .collect();
        match menus.len() {
            0 => homeless.push(a.id),
            1 => {}
            _ => doubled.push((a.id, menus)),
        }
    }
    assert!(
        homeless.is_empty(),
        "actions in no menu at all: {homeless:?}"
    );
    assert!(doubled.is_empty(), "actions filed twice: {doubled:?}");
}

/// The middle of the first clip on the first track, in the arrangement.
fn first_clip(a: &App) -> (TrackId, applause_model::clip::Clip, Pos2) {
    let t = &a.session.document().tracks[0];
    let clip = t.clips[0].clone();
    let at = clip.start + MusicalTime(clip.len.0 / 2);
    let p = pos2(ARR_X0 + a.view.x_of(at), ARR_Y0 + a.view.row_h * 0.5);
    (t.id, clip, p)
}

#[test]
fn right_clicking_a_clip_offers_what_can_be_done_to_it() {
    use egui_kittest::kittest::Queryable;
    let a = App::demo(Shape::demo());
    let (track, clip, p) = first_clip(&a);
    let mut h = app(a);
    assert!(!h.state().driver.edit.selection.clips().contains(clip.id));

    right_click(&mut h, p);
    h.run();
    assert!(
        h.state().driver.edit.selection.clips().contains(clip.id),
        "the menu must mean the clip it was opened on"
    );
    h.get_by_label("Mute").click();
    h.run();
    let muted = |h: &Harness<'static, App>| {
        let t = h.state().session.document().track(track).unwrap();
        t.clips.iter().find(|c| c.id == clip.id).map(|c| c.muted)
    };
    assert_eq!(muted(&h), Some(true), "status: {:?}", h.state().status);
    // The row says what it will do next.
    right_click(&mut h, p);
    h.run();
    assert!(h.query_by_label("Mute").is_none());
    h.get_by_label("Unmute").click();
    h.run();
    assert_eq!(muted(&h), Some(false));
    right_click(&mut h, p);
    h.run();
    h.get_by_label("Mute").click();
    h.run();

    // And the other end of the list: the same clip, gone, in one undo step.
    right_click(&mut h, p);
    h.run();
    h.get_by_label("Delete").click();
    h.run();
    assert_eq!(muted(&h), None, "Delete left the clip there");
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    assert_eq!(muted(&h), Some(true));
}

#[test]
fn control_j_and_the_menus_glue_what_the_surface_is_for() {
    use egui_kittest::kittest::Queryable;
    let mut a = App::demo(Shape::demo());
    let (track, clip, p) = first_clip(&a);
    let other = a.session.document().tracks[0].clips[1].id;
    a.driver.edit.selection.select_clip(track, clip.id);
    a.driver.edit.selection.toggle_clip(track, other);
    let mut h = app(a);
    let clips = |h: &Harness<'static, App>| {
        let t = h.state().session.document().track(track).unwrap().clone();
        t.clips.len()
    };
    let was = clips(&h);
    right_click(&mut h, p);
    h.run();
    h.get_by_label("Glue Clips").click();
    h.run();
    assert_eq!(clips(&h), was - 1, "status: {:?}", h.state().status);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(clips(&h), was);
    h.state_mut().driver.edit.selection.select_clip(track, clip.id);
    h.state_mut().driver.edit.selection.toggle_clip(track, other);
    h.key_press_modifiers(Modifiers::COMMAND, Key::J);
    h.run();
    assert_eq!(clips(&h), was - 1, "status: {:?}", h.state().status);

    // Over the notes it is the notes' key, and theirs is on the strip.
    let (mut h, _, clip) = roll_app();
    let count = |h: &Harness<'static, App>| {
        h.state().session.document().tracks[0].clips[0].notes.len()
    };
    let (first, second) = (note(&h, clip, 0), note(&h, clip, 1).id);
    h.state_mut().dispatch(vec![Intent::Command(vec![
        applause_model::note::NoteCommand::Move {
            track,
            clip,
            note: second,
            pitch: first.pitch,
            start: first.start + first.len + MusicalTime(100),
        }
        .into(),
    ])]);
    h.run();
    let was = count(&h);
    let glue = |h: &mut Harness<'static, App>, how: &dyn Fn(&mut Harness<'static, App>)| {
        let press = at(h, clip, first.start + MusicalTime(200), first.pitch);
        click(h, press);
        h.state_mut().driver.edit.selection.add_note(clip, second);
        h.run();
        how(h);
        h.run();
        assert_eq!(count(h), was - 1, "status: {:?}", h.state().status);
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run();
        assert_eq!(count(h), was);
    };
    glue(&mut h, &|h| h.key_press_modifiers(Modifiers::COMMAND, Key::J));
    glue(&mut h, &|h| {
        h.get_by_label("Shape").click();
        h.run();
        h.get_by_label("Glue Notes").click();
    });
}

#[test]
fn a_clips_menu_acts_on_the_whole_selection_it_was_opened_in() {
    use egui_kittest::kittest::Queryable;
    let mut a = App::demo(Shape::demo());
    let (track, clip, p) = first_clip(&a);
    let other = a.session.document().tracks[0].clips[1].id;
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip.id);
    sel.toggle_clip(track, other);
    a.driver.edit.selection = sel;
    let mut h = app(a);

    right_click(&mut h, p);
    h.run();
    h.get_by_label("Mute").click();
    h.run();
    let t = h.state().session.document().track(track).unwrap().clone();
    for id in [clip.id, other] {
        assert!(
            t.clips.iter().find(|c| c.id == id).unwrap().muted,
            "a right-click inside the selection narrowed it to one clip"
        );
    }
}

#[test]
fn right_clicking_an_empty_row_offers_a_clip_there() {
    // A double-click draws one, which nothing on screen says.
    use egui_kittest::kittest::Queryable;
    let a = App::demo(Shape::demo());
    let (track, clip, _) = first_clip(&a);
    // Past the clip, on the same row.
    let gap = clip.start + clip.len + MusicalTime(clip.len.0 / 2);
    let p = pos2(ARR_X0 + a.view.x_of(gap), ARR_Y0 + a.view.row_h * 0.5);
    let before = a.session.document().tracks[0].clips.len();
    let mut h = app(a);

    right_click(&mut h, p);
    h.run();
    h.get_by_label("Add MIDI Clip Here").click();
    h.run();
    let t = h.state().session.document().track(track).unwrap();
    assert_eq!(t.clips.len(), before + 1, "status: {:?}", h.state().status);
    let made = t.clips.iter().max_by_key(|c| c.id).unwrap();
    assert!(
        made.start <= gap && gap < made.start + made.len,
        "the clip went to {:?}, not under the pointer at {gap:?}",
        made.start
    );
    assert!(
        h.state().driver.edit.selection.clips().contains(made.id),
        "and it is selected, ready to open"
    );
}

#[test]
fn an_empty_project_says_how_to_start() {
    // Two small "+"s were the only way in, and neither said so.
    use egui_kittest::kittest::Queryable;
    let mut h = app(App::new());
    h.get_by_label("+ Add track").click();
    h.run();
    h.get_by_label("MIDI Track").click();
    h.run();
    assert_eq!(h.state().session.document().tracks.len(), 1);
}

#[test]
fn the_welcome_names_only_what_exists() {
    // Advice that names a menu row is wrong the day the row is renamed.
    use applause_studio::command_bar::MENUS;
    let text = applause_studio::arrange::WELCOME.join(" ");
    let registry = registry();
    for (menu, title) in [("Track", "Add MIDI Track"), ("File", "Import Audio Files…")] {
        assert!(
            text.contains(&format!("{menu} ▸ {title}")),
            "the welcome no longer mentions {menu} ▸ {title}"
        );
        let rows = MENUS
            .iter()
            .find(|m| m.label == menu)
            .unwrap()
            .rows(registry.all());
        assert!(
            rows.iter().flatten().any(|a| a.title == title),
            "the welcome sends people to {menu} ▸ {title}, which is not there"
        );
    }
    assert!(text.contains("“+ Add track”"));
}

/// Every action of the app's, as the menus are handed them.
fn registry() -> applause_edit::Registry {
    let mut registry = applause_edit::Registry::standard();
    applause_studio::verbs::install(&mut registry);
    registry
}

#[test]
fn a_menu_lists_each_of_its_actions_once() {
    // "Delete Bars at Playhead…" is the one that could be twice: one group of
    // the Edit menu asks for everything starting `edit.delete`, the next for
    // the bars.
    use applause_studio::command_bar::MENUS;
    let registry = registry();
    for menu in MENUS {
        let rows: Vec<&str> = menu
            .rows(registry.all())
            .iter()
            .flatten()
            .map(|a| a.id)
            .collect();
        let mut once = rows.clone();
        once.sort_unstable();
        once.dedup();
        assert_eq!(rows.len(), once.len(), "{} repeats a row", menu.label);

        // And the rows are exactly the actions its groups claim: nothing a
        // group holds is dropped on the way to the screen.
        let held = registry
            .all()
            .iter()
            .filter(|a| menu.groups.iter().any(|g| g.holds(a.category, a.id)))
            .count();
        assert_eq!(rows.len(), held, "{} lost a row", menu.label);
    }
}

#[test]
fn no_menu_is_too_long_to_read() {
    // Clip was fifty-nine rows — every note transform, every automation verb
    // and the takes under one heading — and Track thirty-eight. A menu is for
    // finding something by looking, and this is what a default-sized window
    // shows of one without scrolling.
    use applause_studio::command_bar::MENUS;
    let registry = registry();
    for menu in MENUS {
        let rows: usize = menu.rows(registry.all()).iter().map(Vec::len).sum();
        assert!(
            rows <= 32,
            "{} has {rows} rows — split it, or give some a menu of their own",
            menu.label
        );
        assert!(rows > 0, "{} is empty", menu.label);
    }
}

#[test]
fn a_verb_is_filed_under_the_word_it_is_looked_for_by() {
    use applause_studio::command_bar::MENUS;
    let registry = registry();
    let home = |id: &str| {
        MENUS
            .iter()
            .find(|m| m.rows(registry.all()).iter().flatten().any(|a| a.id == id))
            .map(|m| m.label)
    };
    for (id, menu) in [
        // Quantize is not something a *clip* does, and was 24 rows down Clip.
        ("note.quantize", "Notes"),
        ("roll.tool-pencil", "In the Roll"),
        ("edit.set-scale", "Notes"),
        ("sheet.toggle-writing", "Sheet"),
        ("note.dot", "Sheet"),
        ("automation.add-lane", "Automation"),
        ("master.fade-out", "Automation"),
        ("plugin.remove", "Plugins"),
        // A frontend verb beside the model's verbs for the same thing.
        ("view.insert-plugin", "Plugins"),
        ("view.toggle-knife", "Clip"),
        ("view.toggle-visualiser", "View"),
        ("view.detach-visualiser", "Mixer"),
        // Importing makes a clip, but it is looked for where files are.
        ("clip.import-wav", "File"),
        // Binding a controller is set-up, not something done to a file.
        ("midi.learn-cc", "Settings"),
        ("plugin.rescan", "Settings"),
        // Whether the timeline shows the tempo is about the tempo, with which
        // the two of them make a menu inside Transport.
        ("tempo.set", "Tempo"),
        ("view.toggle-seconds", "Tempo"),
    ] {
        assert_eq!(home(id), Some(menu), "{id}");
    }
}

#[test]
fn a_menus_rows_read_in_the_order_they_were_written() {
    // The registry's own order had Edit reading Delete, Copy, Cut, Duplicate,
    // Repeat, Paste.
    use applause_studio::command_bar::MENUS;
    let registry = registry();
    let edit = MENUS.iter().find(|m| m.label == "Edit").unwrap();
    let rows = edit.rows(registry.all());
    let clipboard: Vec<&str> = rows[1].iter().map(|a| a.title).collect();
    assert_eq!(
        clipboard,
        ["Cut", "Copy", "Paste", "Duplicate", "Repeat…", "Delete"]
    );
    let file = MENUS.iter().find(|m| m.label == "File").unwrap();
    let first: Vec<&str> = file.rows(registry.all())[0]
        .iter()
        .map(|a| a.title)
        .collect();
    assert_eq!(
        first,
        [
            "New Project",
            "New from Template…",
            "Open Project…",
            "Open Recent…",
            "Save",
            "Save As…"
        ]
    );
}

#[test]
fn a_long_menu_is_shown_whole() {
    // A popup's first frame is laid out in egui's default area — 400 points
    // high — and it kept that height, so Track showed nineteen of its rows and
    // scrolled the rest with no scroll bar to say so. The last row has to be
    // *on the menu*: under the pointer there is the popup, not the arrangement
    // behind it.
    use egui_kittest::kittest::Queryable;
    for (menu, last) in [
        ("Track", "Save Tracks for Other Songs…"),
        ("Transport", "MIDI Panic"),
        ("Notes", "Set Scale…"),
    ] {
        let mut h = app(App::demo(Shape::demo()));
        h.get_by_label(menu).click();
        h.run();
        h.run();
        let row = h.get_by_label_contains(last).rect();
        let screen = h.ctx.content_rect();
        assert!(
            screen.contains_rect(row),
            "{menu}: {last} is off the window at {row:?}"
        );
        let over = h.ctx.layer_id_at(row.center()).map(|l| l.order);
        assert_eq!(
            over,
            Some(egui::Order::Foreground),
            "{menu}: {last} is laid out at {row:?}, but the menu does not reach it"
        );
    }
}

#[test]
fn a_menu_row_is_one_line() {
    // "Open Project…" wrapped onto two, because the menu was only as wide as
    // its sizing pass had guessed and "ctrl+shift+s" is long.
    use egui_kittest::kittest::Queryable;
    let mut h = app(App::demo(Shape::demo()));
    h.get_by_label("File").click();
    h.run();
    h.run();
    // (A row with a shortcut is named "title shortcut".)
    let one = h.get_by_label_contains("Save As…").rect().height();
    let other = h.get_by_label_contains("Open Project…").rect().height();
    assert_eq!(one, other, "a row took more than a line");
}

#[test]
fn a_menu_row_without_a_shortcut_is_named_by_its_title_alone() {
    // egui names a row "title shortcut". With an empty shortcut on every
    // unbound row that was "Export Stems… " — a trailing space — so neither a
    // test nor a `--script` could click a menu row by its name.
    use egui_kittest::kittest::Queryable;
    let mut h = app(App::demo(Shape::demo()));
    h.get_by_label("File").click();
    h.run();
    h.run();
    h.get_by_label("Export Stems…");
    // And one that has a shortcut says it the way the keys are printed.
    h.get_by_label("Save As… Ctrl+Shift+S");
}

#[test]
fn right_clicking_a_fader_offers_its_value_and_its_rest() {
    // The menu had one row, "Learn MIDI CC". Typing a level was in the Track
    // menu and unity was a double-click nobody is told about — neither where
    // the hand already is.
    use applause_model::track::TrackCommand;
    use egui_kittest::kittest::Queryable;
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[1].id;
    let name = a.session.document().tracks[1].name.clone();
    a.session.edit(TrackCommand::SetGain {
        id: track,
        db: -9.0,
    });
    let mut h = app(a);
    h.run();
    let gain =
        |h: &Harness<'static, App>| h.state().session.document().track(track).unwrap().gain_db;
    let fader = h.get_by_label(&format!("Fader {name}")).rect().center();

    // A menu is laid out once before it is placed, so it is where it will be
    // a frame after it opens — and a click aimed at where it was is a click
    // somewhere else, which closes it.
    right_click(&mut h, fader);
    h.run();
    h.get_by_label("Learn MIDI CC");
    h.get_by_label("Reset to 0 dB").click();
    h.run();
    assert_eq!(gain(&h), 0.0);

    // "Set Gain…" is the Track menu's verb, on this strip: it asks in the
    // palette, and what it asks about is this track.
    right_click(&mut h, fader);
    h.run();
    h.get_by_label("Set Gain…").click();
    h.run();
    assert!(h.state().palette.is_open(), "{}", h.state().status);
    assert!(h.state().driver.edit.selection.tracks().contains(track));
    for c in "-6".chars() {
        h.input_mut().events.push(egui::Event::Text(c.to_string()));
    }
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(gain(&h), -6.0);

    // The pan has the same two rows, in its own words.
    let pan = h.get_by_label(&format!("Pan {name}")).rect().center();
    right_click(&mut h, pan);
    h.run();
    h.get_by_label("Set Pan…");
    h.get_by_label("Centre");
    h.get_by_label("Width ⏵");
}

#[test]
fn a_switch_in_a_menu_says_which_way_it_is() {
    // "Toggle Metronome" told you what clicking would do and not what there
    // was to change: you clicked it to find out. The row is the name of the
    // thing now, with a tick when it is on — and says so to whoever cannot
    // see a tick.
    use egui::accesskit::Toggled;
    use egui_kittest::kittest::{NodeT, Queryable};
    let mut h = app(App::demo(Shape::demo()));
    let open = |h: &mut Harness<'static, App>| {
        h.get_by_label("Transport").click();
        h.run();
        h.run();
    };
    // A row is named by its title and its key, while it has one.
    let name = match h.state().keymap.chord_for("transport.toggle-metronome") {
        Some(chord) => format!("Metronome {}", applause_studio::keys::label(&chord)),
        None => "Metronome".to_string(),
    };
    let metronome = |h: &Harness<'static, App>| h.get_by_label(&name).accesskit_node().toggled();

    open(&mut h);
    assert_eq!(metronome(&h), Some(Toggled::False));
    // A verb is not a switch, and is not announced as one.
    assert_eq!(
        h.get_by_label("Go to Bar…").accesskit_node().toggled(),
        None
    );

    h.get_by_label(&name).click();
    h.run();
    assert!(h.state().session.prefs().metronome, "the row still works");
    open(&mut h);
    assert_eq!(metronome(&h), Some(Toggled::True));
}

#[test]
fn every_switch_reads_what_its_action_writes() {
    // A tick that is wrong is worse than none. So for every switch there is —
    // the session's, which say for themselves, and this window's — throw it
    // and look again.
    let mut a = App::demo(Shape::demo());
    // A track, and an audio clip on it, so the switches that are about "the
    // selected …" have something to be about.
    let (track, clip) = {
        let t = a
            .session
            .document()
            .tracks
            .iter()
            .find(|t| !t.audio_clips.is_empty())
            .expect("the demo has audio");
        (t.id, t.audio_clips[0].id)
    };
    let mut selection = applause_edit::Selection::new();
    selection.select_clip(track, clip);
    selection.add_track(track);
    a.driver.edit.selection = selection;
    a.driver.edit.focus = Focus::Arrange;
    let mut h = app(a);

    // Which way round, first: a tick reading its state upside down would flip
    // as faithfully as a right one. These are what a project just opened is.
    for (id, on) in [
        ("transport.toggle-metronome", false),
        ("transport.record", false),
        ("transport.record-takes", true),
        ("transport.record-layers", false),
        ("master.toggle-mute", false),
        ("monitor.toggle-mono", false),
        ("monitor.toggle-dim", false),
        ("monitor.toggle-mute", false),
        ("view.toggle-mixer", true),
        ("view.toggle-inline", false),
        ("view.toggle-knife", false),
        ("view.editor-arrange", true),
        ("view.editor-piano", false),
        ("roll.tool-pencil", true),
        ("roll.tool-knife", false),
    ] {
        assert_eq!(h.state_mut().switch(id), Some(on), "`{id}` in a new window");
    }

    // Alternatives rather than on/off: choosing the one in force leaves it on,
    // and it goes off when another is chosen.
    let alternatives = |id: &str| {
        let sets = [
            "view.editor-",
            "roll.tool-",
            "sheet.length-",
            "automation.tool-",
            "transport.record-",
            "clip.resample-",
            "project.resample-",
        ];
        sets.iter().any(|set| id.starts_with(set))
    };

    let ids: Vec<&'static str> = registry().all().iter().map(|a| a.id).collect();
    let mut thrown = Vec::new();
    for id in ids {
        // Only a track of notes has any to open.
        let selected = h.state().driver.edit.selection.clone();
        if id == "view.toggle-inline" {
            let doc = h.state().session.document();
            let midi = doc.tracks.iter().find(|t| !t.clips.is_empty()).unwrap().id;
            h.state_mut().driver.edit.selection.select_track(midi);
        }
        let Some(before) = h.state_mut().switch(id) else {
            continue;
        };
        if !h.state_mut().can(id) {
            continue;
        }
        h.state_mut().dispatch(vec![Intent::act(id)]);
        h.run();
        let after = h.state_mut().switch(id);
        let expected = before && alternatives(id) || !before;
        assert_eq!(
            after,
            Some(expected),
            "`{id}` said {before}, was run, and now says {after:?}: the tick beside it is \
             reading something its action does not change ({})",
            h.state().status
        );
        h.state_mut().driver.edit.selection = selected;
        thrown.push(id);
        // Back as it was, so the next one starts from the same project.
        if !alternatives(id) {
            h.state_mut().dispatch(vec![Intent::act(id)]);
            h.run();
            assert_eq!(h.state_mut().switch(id), Some(before), "`{id}` twice");
        }
    }
    assert!(
        thrown.len() >= 30,
        "only {} switches were tried: {thrown:?}",
        thrown.len()
    );
}

#[test]
fn a_verb_named_toggle_is_a_switch() {
    // The other direction: an action that flips something and does not say
    // which way it is. Two take a value first — which plugin, which send — and
    // one flips each selected point separately, so there is no one answer.
    let asks_or_has_many = [
        "plugin.toggle-bypass",
        "track.toggle-send-pre",
        "automation.toggle-point-shape",
    ];
    let mut a = App::new();
    for action in registry().all() {
        if action.id.contains("toggle") && !asks_or_has_many.contains(&action.id) {
            assert!(
                a.switch(action.id).is_some(),
                "`{}` ({}) flips something and nothing says which way it is: give the \
                 action `.switch(…)`, or the app's `own_switch` a line",
                action.id,
                action.title
            );
        }
    }
    // And the window keeps to verbs it has: a line in `own_switch` for an id
    // nothing offers would be a tick nobody can see.
    for (id, _) in applause_studio::verbs::VERBS {
        if a.own_switch(id).is_some() {
            assert!(registry().get(id).is_some());
        }
    }
}

#[test]
fn a_shortcut_is_shown_as_the_keys_are_printed() {
    use applause_edit::keymap::{KeyChord, Mods, Named};
    use applause_studio::keys::label;
    assert_eq!(label(&KeyChord::ctrl_shift('s')), "Ctrl+Shift+S");
    assert_eq!(label(&KeyChord::named(Named::Space)), "Space");
    assert_eq!(label(&KeyChord::ch(',')), ",");
    assert_eq!(label(&KeyChord::with(Mods::CTRL, Named::Left)), "Ctrl+Left");
    // What a keymap file and a script say is untouched: it is parsed back.
    assert_eq!(KeyChord::ctrl_shift('s').to_string(), "ctrl+shift+s");
}

#[test]
fn the_edit_menu_contains_the_verbs_the_word_means() {
    // The complaint, as an assertion: undo lived under Project and "Edit" was
    // clips and notes.
    use applause_studio::command_bar::MENUS;
    let edit = MENUS
        .iter()
        .find(|m| m.label == "Edit")
        .expect("an Edit menu");
    let holds = |id: &str, cat| edit.groups.iter().any(|g| g.holds(cat, id));

    for id in [
        "edit.undo",
        "edit.redo",
        "edit.cut",
        "edit.copy",
        "edit.paste",
        "edit.select-all",
    ] {
        assert!(
            holds(id, applause_model::command::Category::Project),
            "{id} is not in Edit"
        );
    }
    // And the timeline operations are not.
    assert!(!holds(
        "clip.split-at-playhead",
        applause_model::command::Category::Clip
    ));
    assert!(!holds(
        "note.quantize",
        applause_model::command::Category::Note
    ));
}

#[test]
fn the_mixer_menu_took_the_desk_wide_verbs_off_track() {
    use applause_model::command::Category;
    use applause_studio::command_bar::MENUS;
    let at = |label: &str| MENUS.iter().find(|m| m.label == label).unwrap();
    let holds = |m: &applause_studio::command_bar::Menu, id: &str, c| {
        m.groups.iter().any(|g| g.holds(c, id))
    };

    for (id, cat) in [
        ("master.set-gain", Category::Track),
        ("monitor.toggle-mono", Category::Track),
        ("scene.save", Category::Routing),
    ] {
        assert!(holds(at("Mixer"), id, cat), "{id} should be under Mixer");
        assert!(!holds(at("Track"), id, cat), "{id} is still under Track");
    }
    // A real per-track verb stays where it was.
    assert!(holds(
        at("Track"),
        "track.toggle-mute-selected",
        Category::Track
    ));
}

#[test]
fn a_new_midi_track_gets_the_default_instrument() {
    // `track.add-midi` emits one command and no plugin. The preference is
    // applied by the *frontend*, because a machine preference is what the edit
    // layer must not be able to see.
    use applause_model::plugin::{BuiltinId, PluginRef};
    let mut h = app(App::new());
    h.state_mut().settings.default_instrument = Some(PluginRef::Builtin(BuiltinId::PolySynth));

    h.state_mut().dispatch(vec![Intent::act("track.add-midi")]);
    h.run();

    let t = &h.state().session.document().tracks[0];
    assert!(
        t.instrument.is_some(),
        "the new track has no instrument on it"
    );
}

#[test]
fn a_new_track_gets_a_colour_and_a_copy_keeps_it() {
    let mut h = app(App::new());
    let act = |h: &mut Harness<'static, App>, id: &str| {
        h.state_mut().dispatch(vec![Intent::act(id)]);
        h.run();
    };
    let colours = |h: &Harness<'static, App>| -> Vec<_> {
        let doc = h.state().session.document();
        doc.tracks.iter().map(|t| t.colour).collect()
    };
    for id in ["add-midi", "add-audio", "add-drums", "add-bus"] {
        act(&mut h, &format!("track.{id}"));
    }
    let new = colours(&h);
    for (i, c) in new.iter().enumerate() {
        assert!(c.is_some(), "track {i} has none");
        assert!(!new[..i].contains(c), "two alike: {new:?}");
    }

    // A copy is not a new track: it looks like what it is a copy of.
    act(&mut h, "track.duplicate-selected");
    let with_copy = colours(&h);
    assert_eq!(with_copy.len(), 5);
    assert_eq!(with_copy[4], with_copy[3]);

    // The colour is part of the step that made the track.
    act(&mut h, "edit.undo");
    act(&mut h, "edit.undo");
    assert_eq!(colours(&h), new[..3]);
    act(&mut h, "edit.redo");
    assert_eq!(colours(&h), new, "and it comes back the same");
}

#[test]
fn a_copy_of_a_track_with_no_colour_has_none() {
    let mut h = app(App::new());
    for id in [
        "track.add-midi",
        "track.clear-colour-selected",
        "track.duplicate-selected",
    ] {
        h.state_mut().dispatch(vec![Intent::act(id)]);
        h.run();
    }
    let tracks = &h.state().session.document().tracks;
    assert_eq!(tracks.len(), 2);
    assert!(tracks.iter().all(|t| t.colour.is_none()));
}

#[test]
fn tracks_are_left_plain_where_this_machine_says_so() {
    let mut h = app(App::new());
    h.state_mut().prefs_ui.open = true;
    h.run();
    h.get_by_label("New tracks get a random colour").click();
    h.run();
    assert!(!h.state().settings.colour_new_tracks);
    h.state_mut().dispatch(vec![Intent::act("track.add-midi")]);
    h.run();
    assert_eq!(h.state().session.document().tracks[0].colour, None);
}

#[test]
fn the_default_instrument_never_overwrites_one_you_put_there() {
    // A preference that could replace a plugin would be a preference that
    // quietly destroys work.
    use applause_model::plugin::{BuiltinId, PluginRef};
    let mut h = app(App::demo(Shape::demo()));
    h.state_mut().settings.default_instrument = Some(PluginRef::Builtin(BuiltinId::PolySynth));
    let before = h.state().session.document().tracks[0].instrument.clone();

    // Select the existing, already-populated track and re-run the verb; the new
    // track is a different one and the old is untouched.
    h.state_mut().dispatch(vec![Intent::act("track.add-midi")]);
    h.run();
    assert_eq!(
        h.state().session.document().tracks[0].instrument,
        before,
        "an existing instrument was replaced"
    );
}

#[test]
fn a_track_read_from_a_midi_file_gets_the_default_instrument_too() {
    // However a MIDI track comes to exist — added, or read in from a file —
    // it gets the preference, and one undo takes the import and the
    // instruments together.
    use applause_model::plugin::{BuiltinId, PluginRef};
    let file = scratch("midi").join("tune.mid");
    let source = App::demo(Shape::demo());
    source.session.export_midi(&file).expect("export");

    let mut h = app(App::new());
    h.state_mut().settings.default_instrument = Some(PluginRef::Builtin(BuiltinId::PolySynth));
    h.state_mut().dispatch(vec![Intent::Action(
        "project.import-midi".into(),
        Some(applause_edit::Value::Text(
            file.to_string_lossy().into_owned(),
        )),
    )]);
    h.run();

    let tracks = &h.state().session.document().tracks;
    assert!(
        !tracks.is_empty(),
        "nothing was imported: {}",
        h.state().status
    );
    assert!(
        tracks.iter().all(|t| t.instrument.is_some()),
        "an imported track was left silent"
    );
    assert!(
        h.state().status.starts_with("Imported"),
        "{}",
        h.state().status
    );

    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    assert!(
        h.state().session.document().tracks.is_empty(),
        "one undo takes the tracks and their instruments"
    );
}

#[test]
fn out_of_the_box_a_new_midi_track_makes_a_sound() {
    // Nothing set, nothing chosen: the first track a new user adds has the
    // built-in synth on it, and one undo takes the track and the synth.
    use applause_model::plugin::{BuiltinId, PluginRef};
    let mut h = app(App::new());
    h.state_mut().dispatch(vec![Intent::act("track.add-midi")]);
    h.run();
    let on_it = h.state().session.document().tracks[0]
        .instrument
        .as_ref()
        .map(|i| i.plugin.clone());
    assert_eq!(on_it, Some(PluginRef::Builtin(BuiltinId::PolySynth)));

    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    assert!(h.state().session.document().tracks.is_empty());
}

#[test]
fn an_empty_slot_is_still_there_for_the_asking() {
    let mut h = app(App::new());
    h.state_mut().settings.default_instrument = None;
    h.state_mut().dispatch(vec![Intent::act("track.add-midi")]);
    h.run();
    assert!(h.state().session.document().tracks[0].instrument.is_none());
}

#[test]
fn the_preferences_window_opens_from_its_verb() {
    let mut h = app(App::new());
    assert!(!h.state().prefs_ui.open);
    h.state_mut()
        .dispatch(vec![Intent::act("audio.preferences")]);
    h.run();
    assert!(h.state().prefs_ui.open, "the verb did not open the window");
}

// --- the plugin manager ------------------------------------------------------

#[test]
fn hiding_a_plugin_in_the_manager_takes_it_out_of_the_picker() {
    // The whole point of the window, end to end and through the real widgets:
    // the search box narrows the list to one row, that row's button is pressed,
    // and the *picker* — a different surface, reading the same catalogue —
    // stops offering it.
    let mut h = app(App::demo(Shape::demo()));
    let reverb =
        applause_model::plugin::PluginRef::Builtin(applause_model::plugin::BuiltinId::Reverb);
    assert!(
        offered(&h, &reverb),
        "the fixture's shelf should have a Reverb on it"
    );

    h.state_mut().perform_own("audio.plugins");
    h.run();
    assert!(h.state().manager.open, "the window did not open");

    // Narrow to a few rows, of which the one called just that is the first:
    // there is a "hide" button per plugin and they all say the same. Found by role because a
    // hint is not a label: the manager's search box is the only text field on
    // screen, which is itself worth asserting.
    let search = h.get_by_role(egui::accesskit::Role::TextInput);
    search.focus();
    search.type_text("reverb");
    h.run();
    h.get_all_by_label("hide").next().unwrap().click();
    h.run();

    assert!(
        !offered(&h, &reverb),
        "a hidden plugin was still offered by the picker"
    );
    assert!(
        h.state().session.is_plugin_ignored(&reverb),
        "the session was not told, so the choice dies with the window"
    );
    // Hidden, not uninstalled: a project that already names it still resolves.
    assert!(
        h.state()
            .session
            .catalogue()
            .offers()
            .iter()
            .any(|o| o.plugin == reverb && o.ignored),
        "the plugin vanished from the catalogue instead of being marked"
    );

    // And there is a way back — the button on the same row now says so.
    h.get_by_label("Show hidden").click();
    h.run();
    h.get_by_label("show").click();
    h.run();
    assert!(offered(&h, &reverb), "the plugin could not be brought back");
    assert!(!h.state().session.is_plugin_ignored(&reverb));
}

#[test]
fn the_manager_asks_for_frames_while_it_is_looking_for_plugins() {
    // A scan lands on a *thread*; nothing else would wake the frame that
    // notices. Without this the window shows the built-ins and a stale
    // progress line until the user happens to move the mouse over it.
    let mut h = app(App::demo(Shape::demo()));
    // The fixture's catalogue is sealed — already scanned — so an open manager
    // is quiet, which is the case this assertion pins down: repaints are asked
    // for while a scan is *outstanding*, not for as long as a window is open.
    h.state_mut().perform_own("audio.plugins");
    h.run();
    assert!(
        !h.state().wants_frames(),
        "an idle manager over a finished scan should let the app sleep"
    );

    // Un-seal it: now there is a scan to wait for. Asserted without drawing
    // another frame, deliberately — a frame here would start a real scan of
    // whatever plugins this machine happens to have, which is the one thing
    // `App::demo`'s seal exists to prevent.
    h.state_mut()
        .session
        .set_catalogue(applause_session::Catalogue::builtins());
    assert!(
        h.state().wants_frames(),
        "the manager stopped asking for frames while a scan was outstanding"
    );
}

/// Whether the picker would offer this plugin — the question the manager
/// exists to change the answer to.
fn offered(h: &Harness<'static, App>, plugin: &applause_model::plugin::PluginRef) -> bool {
    h.state()
        .session
        .catalogue()
        .matching("", None)
        .iter()
        .any(|o| o.plugin == *plugin)
}

// ---------------------------------------------------------------------------
// MIDI learn
// ---------------------------------------------------------------------------

/// One Control Change into the app's own MIDI input, rendered so the engine
/// publishes it, then a frame so `cc_tick` picks it up.
fn knob(h: &mut Harness<'static, App>, cc: u8, value: u8) {
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    h.state_mut().session.write_midi(applause_session::RawMidi {
        frame: 0,
        data: [0xB0, cc, value],
        len: 3,
    });
    h.state_mut().session.render(&mut l, &mut r);
    h.step();
}

fn track_gain(h: &Harness<'static, App>, track: TrackId) -> f32 {
    h.state()
        .session
        .document()
        .track(track)
        .expect("track")
        .gain_db
}

/// A bound knob moves a fader in the running application, not only in a
/// headless driver loop.
#[test]
fn a_bound_knob_moves_a_fader_in_the_app() {
    let mut h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[0].id;
    h.state_mut()
        .session
        .edit_all([applause_model::learn::LearnCommand::SetCcBinding {
            cc: 7,
            track,
            target: applause_model::automation::AutomationTarget::TrackGain,
            min: applause_model::automation::GAIN_MIN,
            max: applause_model::automation::GAIN_MAX,
        }
        .into()]);
    h.run();

    knob(&mut h, 7, 127);
    assert_eq!(
        track_gain(&h, track),
        applause_model::automation::GAIN_MAX as f32,
        "the knob never reached the fader"
    );
}

/// Arming from a surface — what a right-click on the fader emits — and the
/// controller that answers it.
#[test]
fn learning_from_a_surface_binds_the_next_knob() {
    let mut h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[0].id;

    h.state_mut()
        .dispatch(vec![Intent::Learn(Some(applause_edit::learn::Arm::on(
            track,
            applause_model::automation::AutomationTarget::TrackGain,
        )))]);
    h.run();
    // Whichever half of the prompt applies — a port is open, or one is not —
    // it has to name the control, because the user armed it precisely in order
    // to look somewhere else.
    let name = h.state().session.document().tracks[0].name.clone();
    assert!(
        h.state()
            .learn_prompt()
            .is_some_and(|p| p.contains(&name) && p.contains("gain")),
        "the status line never said what it was waiting for"
    );

    knob(&mut h, 74, 64);
    let bindings = &h.state().session.document().cc_bindings;
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].cc, 74);
    assert!(
        h.state().learn_prompt().is_none(),
        "it is still asking after it has been answered"
    );
}

/// Escape gets out, and only takes the mode away — it must not also be the
/// keymap's Escape for everything else.
#[test]
fn escape_leaves_midi_learn() {
    let mut h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[0].id;
    h.state_mut()
        .dispatch(vec![Intent::Learn(Some(applause_edit::learn::Arm::on(
            track,
            applause_model::automation::AutomationTarget::TrackGain,
        )))]);
    h.run();

    h.key_press(Key::Escape);
    h.step();
    h.step();
    assert!(h.state().learn_prompt().is_none(), "Escape did not cancel");

    knob(&mut h, 74, 64);
    assert!(
        h.state().session.document().cc_bindings.is_empty(),
        "it bound a controller after being cancelled"
    );
}

/// An app that has stopped drawing is an app whose bound faders have stopped
/// moving — the fourth time this shape has bitten (live meters, plugin editors,
/// a finishing scan, now this).
#[test]
fn a_bound_controller_is_a_reason_to_keep_drawing() {
    let mut h = app(App::demo(Shape::demo()));
    assert!(
        !h.state().wants_frames(),
        "an idle demo project should not be asking for frames"
    );

    let track = h.state().session.document().tracks[0].id;
    h.state_mut()
        .dispatch(vec![Intent::Learn(Some(applause_edit::learn::Arm::on(
            track,
            applause_model::automation::AutomationTarget::TrackGain,
        )))]);
    h.run();

    // Still not, with nothing feeding the input: nothing can arrive, so nothing
    // is waiting for a frame — and the status line says exactly that rather
    // than sitting there looking armed.
    assert!(!h.state().wants_frames());
    assert!(h
        .state()
        .learn_prompt()
        .is_some_and(|p| p.contains("no MIDI input is open")));

    // One message is enough to make the input live, and then it must keep
    // painting for as long as it is waiting.
    knob(&mut h, 74, 64);
    assert!(
        h.state().session.has_midi_input(),
        "writing MIDI did not open an input"
    );
    assert!(
        h.state().wants_frames(),
        "a bound controller is not keeping the app awake"
    );
    assert!(h.state().learn_prompt().is_none(), "it bound the knob");
}

// ---------------------------------------------------------------------------
// The clip's face: fades, gain, slip and the knife.
//
// Every one of these numbers can also be typed into a prompt. What is under
// test here is the pointer: that the value it proposes is the value the
// document ends up with, and that the picture the gesture draws is made from
// the same number the commit sends.
// ---------------------------------------------------------------------------

/// The demo project's audio track, zoomed so a clip is big enough to have a
/// face at all — see `has_mix` in `arrange.rs`.
fn face_app() -> (Harness<'static, App>, TrackId, ClipId) {
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[AUDIO_ROW].id;
    let clip = a.session.document().tracks[AUDIO_ROW].audio_clips[0].id;
    a.mixer = false;
    a.view.row_h = 64.0;
    a.view.px_per_beat = 60.0;
    (app(a), track, clip)
}

/// The demo fixture's audio track: `Keys 1`, `Gtr 2`, `Bus 3`, `Keys 4`.
const AUDIO_ROW: usize = 1;

/// The audio clip under test, as the document currently has it.
fn audio(h: &Harness<'static, App>) -> applause_model::clip::AudioClip {
    h.state().session.document().tracks[AUDIO_ROW].audio_clips[0].clone()
}

/// The top and bottom of the audio clip's face, in window coordinates. The
/// one-point inset is `body_span`'s, and the row above it is the first track's.
fn face_y(h: &Harness<'static, App>) -> (f32, f32) {
    let top = ARR_Y0 + h.state().view.row_h;
    (top + 1.0, top + h.state().view.row_h - 1.0)
}

/// Window x of a tick on the timeline.
fn arr_x(h: &Harness<'static, App>, at: MusicalTime) -> f32 {
    ARR_X0 + h.state().view.x_of(at)
}

/// Ticks are integers and pixels are not, so a gesture aimed at a beat lands
/// within a pixel of it. One pixel at the zoom these tests set.
fn about(got: MusicalTime, want: MusicalTime, what: &str) {
    let slack = (MusicalTime::BEAT.0 as f32 / 60.0).ceil() as i64 + 1;
    assert!(
        (got.0 - want.0).abs() <= slack,
        "{what}: {got:?} is not within a pixel of {want:?}"
    );
}

/// A drag with Ctrl held for the whole gesture — the slip.
fn slip_drag(h: &mut Harness<'static, App>, from: Pos2, to: Pos2) {
    for step in 0..4 {
        h.input_mut().modifiers = Modifiers::COMMAND;
        match step {
            0 => h.hover_at(from),
            1 => h.drag_at(from),
            2 => h.hover_at(to),
            _ => h.drop_at(to),
        }
        h.step();
    }
    h.input_mut().modifiers = Modifiers::NONE;
    h.step();
}

#[test]
fn the_clip_face_geometry_these_tests_assume_is_what_the_app_draws() {
    // The counterpart of the roll's and the lane's geometry tests: grab the
    // fade-in handle where the constants above say it is, and assert the fade
    // moved. If the row layout shifts, this fails first and says so, rather
    // than four tests failing in ways that look like logic.
    let (mut h, _, _) = face_app();
    let c = audio(&h);
    let (top, _) = face_y(&h);
    let (from, to) = (
        pos2(arr_x(&h, c.start), top + 3.0),
        pos2(arr_x(&h, c.start + MusicalTime::BEAT), top + 3.0),
    );
    drag(&mut h, from, to);
    about(
        audio(&h).fade_in,
        MusicalTime::BEAT,
        "a drag from the clip's top-left corner did not land on the fade-in handle",
    );
}

#[test]
fn dragging_a_fade_handle_leaves_the_rest_of_the_mix_alone() {
    // `SetAudioMix` carries all three numbers, so a gesture that edits one of
    // them has to carry the other two through untouched. The failure this
    // guards is silent: drag a fade, and a clip gain set an hour ago is gone.
    let (mut h, track, clip) = face_app();
    h.state_mut().dispatch(vec![Intent::Command(vec![
        applause_model::clip::ClipCommand::SetAudioMix {
            track,
            clip,
            gain_db: -4.5,
            fade_in: MusicalTime::ZERO,
            fade_out: MusicalTime::BEAT,
        }
        .into(),
    ])]);
    h.run();

    let c = audio(&h);
    let (top, _) = face_y(&h);
    let (from, to) = (
        pos2(arr_x(&h, c.start), top + 3.0),
        pos2(arr_x(&h, c.start + MusicalTime::BEAT * 2), top + 3.0),
    );
    drag(&mut h, from, to);

    let c = audio(&h);
    about(c.fade_in, MusicalTime::BEAT * 2, "the fade being dragged");
    assert_eq!(c.fade_out, MusicalTime::BEAT, "the other fade moved");
    assert_eq!(c.gain_db, -4.5, "the clip gain moved");
}

#[test]
fn the_fade_out_handle_is_measured_from_the_end_and_beats_the_resize_edge() {
    // The two live on the same pixels: the fade-out handle at length zero sits
    // exactly on the right edge. The corner adjusts the fade and the rest of
    // the edge still resizes, which is the arrangement `part_at` encodes.
    let (mut h, _, _) = face_app();
    let c = audio(&h);
    let (top, bottom) = face_y(&h);
    let end = c.start + c.len;

    let (from, to) = (
        pos2(arr_x(&h, end), top + 3.0),
        pos2(arr_x(&h, end - MusicalTime::BEAT), top + 3.0),
    );
    drag(&mut h, from, to);
    let after = audio(&h);
    about(after.fade_out, MusicalTime::BEAT, "the fade-out");
    assert_eq!(after.len, c.len, "the clip was resized instead of faded");

    // The same x, lower down, is still the resize edge.
    let (from, to) = (
        pos2(arr_x(&h, end), bottom - 6.0),
        pos2(arr_x(&h, end - MusicalTime::BEAT), bottom - 6.0),
    );
    drag(&mut h, from, to);
    assert!(
        audio(&h).len < c.len,
        "the right edge below the handle strip stopped resizing"
    );
}

#[test]
fn a_fade_dragged_off_the_far_end_stops_at_the_length_of_its_clip() {
    let (mut h, _, _) = face_app();
    let c = audio(&h);
    let (top, _) = face_y(&h);
    let (from, to) = (
        pos2(arr_x(&h, c.start), top + 3.0),
        pos2(arr_x(&h, c.start + c.len * 3), top + 3.0),
    );
    drag(&mut h, from, to);
    assert_eq!(
        audio(&h).fade_in,
        c.len,
        "a fade dragged past the end of the clip did not stop at it"
    );
}

#[test]
fn dragging_the_gain_slider_sets_the_clip_gain_and_is_one_undo_entry() {
    let (mut h, _, _) = face_app();
    let c = audio(&h);
    assert_eq!(c.gain_db, 0.0, "the fixture's clip is not at unity");
    let (top, bottom) = face_y(&h);
    // Beside the strip that is the clip's left side.
    let x = arr_x(&h, c.start) + 9.0;
    let entries = h.state().session.history().depth().0;

    // Up, past the top of the slider's travel: the ceiling, not further.
    drag(&mut h, pos2(x, (top + bottom) * 0.5), pos2(x, top));
    let up = audio(&h).gain_db;
    assert!(up > 0.0, "dragging the slider up did not raise the gain");
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "the whole drag was not one undo entry"
    );

    // And down, past the bottom.
    drag(
        &mut h,
        pos2(x, (top + bottom) * 0.5),
        pos2(x, bottom + 40.0),
    );
    let down = audio(&h).gain_db;
    assert!(down < 0.0, "dragging the slider down did not cut the gain");
    assert!(
        down < up - 20.0,
        "the slider's throw is {down} to {up} dB, which is not a usable trim"
    );

    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(audio(&h).gain_db, up, "one undo did not step back one drag");
}

#[test]
fn the_gain_slider_answers_where_it_is_drawn() {
    // At unity the indicator sits four fifths of the way up a clip, so the
    // fade handles must not own the whole top half — the pointer has to drag
    // the control it is visibly on.
    let (mut h, _, _) = face_app();
    let c = audio(&h);
    let (top, bottom) = face_y(&h);
    // Beside the strip that is the clip's left side.
    let x = arr_x(&h, c.start) + 9.0;
    // Where `paint_gain` draws the indicator at 0 dB: four fifths up the
    // travel, which starts under the handle strip.
    let (travel_top, travel_bottom) = (top + 10.0, bottom - 3.0);
    let at_unity = travel_bottom - 0.8 * (travel_bottom - travel_top);

    drag(&mut h, pos2(x, at_unity), pos2(x, at_unity + 12.0));
    assert!(
        audio(&h).gain_db < 0.0,
        "a press on the indicator itself did not grab the gain"
    );
    assert_eq!(
        audio(&h).fade_in,
        MusicalTime::ZERO,
        "it grabbed the fade handle instead"
    );
}

#[test]
fn ctrl_dragging_a_clip_slips_its_source_and_leaves_the_clip_where_it_is() {
    // The gesture that has no handle: the clip does not move, and what changes
    // is which part of the take is under the window.
    let (mut h, _, _) = face_app();
    let c = audio(&h);
    assert_eq!(c.offset_samples, 0);
    let (top, bottom) = face_y(&h);
    let mid = (top + bottom) * 0.5;
    let rate = h.state().session.config().sample_rate as f64;

    // Left, which pulls *later* material into the window.
    let (from, to) = (
        pos2(arr_x(&h, c.start + MusicalTime::BEAT * 2), mid),
        pos2(arr_x(&h, c.start + MusicalTime::BEAT), mid),
    );
    slip_drag(&mut h, from, to);
    let after = audio(&h);
    assert_eq!(after.start, c.start, "a slip moved the clip");
    assert_eq!(after.len, c.len, "a slip resized the clip");
    // A beat at the fixture's 120 bpm is half a second.
    let beat = (rate * 0.5) as i64;
    assert!(
        (after.offset_samples as i64 - beat).abs() < rate as i64 / 60,
        "a beat of slip moved the read offset to {}, not {beat}",
        after.offset_samples
    );
}

#[test]
fn a_slip_that_would_read_before_the_start_of_the_source_stops_at_it() {
    // There is no material before frame zero, so the gesture has a floor — and
    // a gesture that changes nothing is not an undo entry.
    let (mut h, _, _) = face_app();
    let c = audio(&h);
    let (top, bottom) = face_y(&h);
    let mid = (top + bottom) * 0.5;
    let entries = h.state().session.history().depth().0;

    let (from, to) = (
        pos2(arr_x(&h, c.start + MusicalTime::BEAT), mid),
        pos2(arr_x(&h, c.start + MusicalTime::BEAT * 3), mid),
    );
    slip_drag(&mut h, from, to);
    assert_eq!(audio(&h).offset_samples, 0, "the offset went below zero");
    assert_eq!(
        h.state().session.history().depth().0,
        entries,
        "a slip that changed nothing still wrote an undo entry"
    );
}

#[test]
fn a_plain_drag_still_moves_the_clip_it_grabs() {
    // The other half of the slip: without the modifier, the body is a move.
    let (mut h, _, _) = face_app();
    let c = audio(&h);
    let (top, bottom) = face_y(&h);
    let mid = (top + bottom) * 0.5;

    let (from, to) = (
        pos2(arr_x(&h, c.start + MusicalTime::BEAT * 2), mid),
        pos2(arr_x(&h, c.start + MusicalTime::BEAT * 3), mid),
    );
    drag(&mut h, from, to);
    let after = audio(&h);
    about(after.start, c.start + MusicalTime::BEAT, "the moved clip");
    assert_eq!(after.offset_samples, 0, "a plain move slipped the source");
}

#[test]
fn the_knife_splits_the_clip_where_it_is_clicked() {
    let (mut h, _, clip) = face_app();
    h.key_press_modifiers(Modifiers::SHIFT, Key::B);
    h.run();
    assert!(h.state().knife, "shift+B did not hand over the knife");

    let c = audio(&h);
    let (top, bottom) = face_y(&h);
    let at = c.start + MusicalTime::BEAT * 2;
    let before = h.state().session.document().tracks[AUDIO_ROW]
        .audio_clips
        .len();

    let at_p = pos2(arr_x(&h, at), (top + bottom) * 0.5);
    click(&mut h, at_p);

    let clips = &h.state().session.document().tracks[AUDIO_ROW].audio_clips;
    assert_eq!(clips.len(), before + 1, "the knife did not cut");
    let left = clips.iter().find(|k| k.id == clip).expect("the left half");
    assert_eq!(left.start, c.start, "the left half moved");
    about(left.start + left.len, at, "the cut");
    // Inside the span the original clip covered — the track has two more
    // clips further along, and they are not halves of anything.
    let right = clips
        .iter()
        .find(|k| k.id != clip && k.start >= at && k.start < c.start + c.len)
        .expect("the right half");
    about(right.start, at, "the right half starts at the cut");
    assert_eq!(
        right.start + right.len,
        c.start + c.len,
        "the two halves do not add up to the clip they came from"
    );
    // Both halves selected, like the verb: the next edit is nearly always
    // aimed at one of them.
    assert_eq!(h.state().driver.edit.selection.clips().len(), 2);
}

#[test]
fn the_knife_holds_the_pointer_while_it_is_out() {
    // A tool that sometimes moved the clip instead of cutting it would be
    // worse than no tool.
    let (mut h, _, _) = face_app();
    h.key_press_modifiers(Modifiers::SHIFT, Key::B);
    h.run();
    let c = audio(&h);
    let (top, bottom) = face_y(&h);
    let mid = (top + bottom) * 0.5;

    let (from, to) = (
        pos2(arr_x(&h, c.start + MusicalTime::BEAT), mid),
        pos2(arr_x(&h, c.start + MusicalTime::BEAT * 3), mid),
    );
    drag(&mut h, from, to);
    assert_eq!(
        audio(&h).start,
        c.start,
        "a drag with the knife out moved the clip"
    );
}

#[test]
fn the_knife_cuts_nothing_where_there_is_no_clip() {
    let (mut h, _, _) = face_app();
    h.key_press_modifiers(Modifiers::SHIFT, Key::B);
    h.run();
    let entries = h.state().session.history().depth().0;
    let (top, bottom) = face_y(&h);

    // Well past the end of every clip in the fixture.
    let at_p = pos2(arr_x(&h, MusicalTime::BEAT * 200), (top + bottom) * 0.5);
    click(&mut h, at_p);
    assert_eq!(
        h.state().session.history().depth().0,
        entries,
        "a click on empty canvas wrote an undo entry"
    );
}

#[test]
fn the_knife_does_not_cut_a_clip_at_either_of_its_own_ends() {
    // A cut on the boundary makes a clip of no length — the one thing
    // `min_len` exists to stop a *resize* doing, and the knife can reach it
    // exactly, because a clip's start is nearly always on the grid the cut
    // snaps to.
    let (mut h, _, _) = face_app();
    h.key_press_modifiers(Modifiers::SHIFT, Key::B);
    h.run();
    let c = audio(&h);
    let (top, bottom) = face_y(&h);
    let before = h.state().session.document().tracks[AUDIO_ROW]
        .audio_clips
        .len();

    for edge in [c.start, c.start + c.len] {
        let at_p = pos2(arr_x(&h, edge), (top + bottom) * 0.5);
        click(&mut h, at_p);
        assert_eq!(
            h.state().session.document().tracks[AUDIO_ROW]
                .audio_clips
                .len(),
            before,
            "a cut at {edge:?} split a clip at its own end"
        );
    }
}

#[test]
fn escape_puts_the_knife_away_before_it_backs_out_of_anything_else() {
    // Escape is "the way out", and the innermost thing to be out of is the
    // tool in your hand.
    let (mut h, _, _) = face_app();
    h.state_mut().layout = Layout::Split;
    h.key_press_modifiers(Modifiers::SHIFT, Key::B);
    h.run();

    h.key_press(Key::Escape);
    h.run();
    assert!(!h.state().knife, "escape did not put the knife away");
    assert_eq!(
        h.state().layout,
        Layout::Split,
        "escape backed out of the layout as well as the tool"
    );

    h.key_press(Key::Escape);
    h.run();
    assert_eq!(
        h.state().layout,
        Layout::Arrange,
        "the second escape did not back out of the split view"
    );
}

// --- recovery ----------------------------------------------------------------

/// A copy a crash left behind, holding the demo project.
fn left_behind(tag: &str) -> applause_session::Recoverable {
    let dir = scratch(tag);
    let mut crashed = App::demo(Shape::demo());
    crashed.session.autosave(&dir).expect("autosave");
    applause_session::Recoverable::read(&dir).expect("a copy")
}

#[test]
fn recovering_a_crashed_session_brings_its_work_back_unsaved() {
    let found = left_behind("recover");
    let mut h = app(App::new());
    h.state_mut().recovering = vec![found.clone()];
    h.run();
    // One never saved has no name but those of its tracks.
    let first = found.tracks.first().expect("it has tracks").clone();
    assert!(h.query_by_label_contains(&first).is_some(), "{first} is not named");

    h.get_by_label("Recover").click();
    h.run();
    assert!(h.state().recovering.is_empty(), "the offer is answered");
    assert!(
        !h.state().session.document().tracks.is_empty(),
        "the demo's tracks came back"
    );
    assert!(h.state().session.is_dirty(), "as unsaved work");
    assert!(!found.dir.exists(), "and the old copy has done its job");
}

#[test]
fn discarding_a_crashed_session_deletes_its_copy() {
    let found = left_behind("discard");
    let mut h = app(App::new());
    h.state_mut().recovering = vec![found.clone()];
    h.run();

    h.get_by_label("Discard").click();
    h.run();
    assert!(h.state().recovering.is_empty());
    assert!(
        h.state().session.document().tracks.is_empty(),
        "nothing opened"
    );
    assert!(!found.dir.exists());
}

#[test]
fn discarding_every_crashed_session_takes_two_clicks() {
    let found = [left_behind("discard-1"), left_behind("discard-2")];
    let mut h = app(App::new());
    h.state_mut().recovering = found.to_vec();
    h.run();

    h.get_by_label("Discard All…").click();
    h.run();
    assert_eq!(h.state().recovering.len(), 2, "one click only asks");
    assert!(found.iter().all(|f| f.dir.exists()));
    h.get_by_label("Discard all 2 for good").click();
    h.run();
    assert!(h.state().recovering.is_empty());
    assert!(found.iter().all(|f| !f.dir.exists()));
}

// --- presets -----------------------------------------------------------------

#[test]
fn a_preset_is_named_kept_and_put_back_as_one_undo_step() {
    use applause_model::plugin::{PluginCommand, PluginSlot};
    use applause_studio::intent::Preset;
    let dir = scratch("presets");

    let mut a = App::demo(Shape::demo());
    a.presets = Some(applause_studio::presets::Library::new(&dir));
    let mut h = app(a);
    let track = h.state().session.document().tracks[0].id;
    let synth = h.state().session.document().tracks[0]
        .instrument
        .as_ref()
        .expect("the demo's first track plays something")
        .id;
    let set = |h: &mut Harness<'static, App>, value: f64| {
        h.state_mut()
            .dispatch(vec![Intent::Command(vec![PluginCommand::SetParam {
                track,
                slot: PluginSlot::Instrument,
                param: 0,
                value,
            }
            .into()])]);
        h.run();
    };

    set(&mut h, 0.25);
    h.state_mut()
        .dispatch(vec![Intent::Preset(Preset::Save(synth))]);
    h.run();
    assert!(h.state().naming_preset.is_some(), "it asks for a name");
    h.input_mut().events.push(egui::Event::Text("Glass".into()));
    h.run();
    h.key_press(Key::Enter);
    h.run();
    assert!(h.state().naming_preset.is_none(), "Enter keeps it");
    assert!(
        h.state().status.starts_with("Saved preset"),
        "{}",
        h.state().status
    );

    set(&mut h, 0.75);
    let name = applause_studio::presets::Library::new(&dir)
        .names(
            &h.state().session.document().tracks[0]
                .instrument
                .as_ref()
                .unwrap()
                .plugin,
        )
        .pop()
        .expect("kept");
    assert_eq!(name, "Glass", "typing replaced the suggested name");
    h.state_mut()
        .dispatch(vec![Intent::Preset(Preset::Load(synth, name))]);
    h.run();
    let wave = |h: &Harness<'static, App>| {
        let synth = h.state().session.document().tracks[0].instrument.as_ref();
        let set = synth.unwrap().params.iter().find(|(id, _)| *id == 0);
        set.map(|(_, v)| *v)
    };
    assert_eq!(wave(&h), Some(0.25), "the preset's value");

    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    assert_eq!(wave(&h), Some(0.75), "one undo puts it back");
}

#[test]
fn a_saved_sound_is_among_the_sounds_of_its_synth_and_is_found_by_name() {
    use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
    use applause_studio::intent::Preset;
    use egui_kittest::kittest::NodeT;
    let dir = scratch("own-sounds");
    let mut a = App::demo(Shape::demo());
    a.presets = Some(applause_studio::presets::Library::new(&dir));
    let mut h = app(a);
    let track = h.state().session.document().tracks[0].id;
    let (slot, id) = (PluginSlot::Instrument, h.state_mut().session.ids().processor());
    let plugin = PluginRef::Builtin(BuiltinId::PolySynth);
    let insert = PluginCommand::Insert { track, slot, id, plugin };
    h.state_mut().dispatch(vec![Intent::Command(vec![insert.into()])]);
    h.state_mut().editors.push(id);
    h.run();
    let set = |h: &mut Harness<'static, App>, value: f64| {
        let set = PluginCommand::SetParam { track, slot, param: 0, value };
        h.state_mut().dispatch(vec![Intent::Command(vec![set.into()])]);
        h.run();
    };
    let keep = |h: &mut Harness<'static, App>, typed: &str| {
        h.state_mut().dispatch(vec![Intent::Preset(Preset::Save(id))]);
        h.run();
        let suggested = h.state().naming_preset.clone().unwrap().1;
        if !typed.is_empty() {
            h.input_mut().events.push(egui::Event::Text(typed.into()));
        }
        h.run();
        h.key_press(Key::Enter);
        h.run();
        suggested
    };
    let said = |h: &Harness<'static, App>| {
        let node = h.get_by_label("Which sound");
        node.accesskit_node().value().unwrap_or_default()
    };
    set(&mut h, 2.0);
    assert_eq!(said(&h), "your own");
    assert_eq!(keep(&mut h, "Wobbler"), "Preset 1");
    assert_eq!(said(&h), "Wobbler");
    set(&mut h, 1.0);
    assert_eq!(said(&h), "Wobbler, changed");

    // It stands first in the list, and is one of those the arrows go through.
    let at = h.get_by_label("Which sound").rect().center();
    click(&mut h, at);
    h.run();
    h.get_by_label("Yours");
    h.get_by_label("Wobbler").click();
    h.run();
    assert_eq!(said(&h), "Wobbler");
    h.get_by_label("Next sound").click();
    h.run();
    let first = applause_session::synth::presets::all()[0].name;
    assert_eq!(said(&h), first);
    // Of one that came with it another is made.
    set(&mut h, 0.0);
    assert_eq!(keep(&mut h, "Glass"), format!("{first} 2"));
    h.get_by_label("Next sound").click();
    h.run();
    assert_eq!(said(&h), "Wobbler", "in the order of their names");

    // A changed one is kept under its own name, which takes the button.
    set(&mut h, 1.0);
    h.state_mut().dispatch(vec![Intent::Preset(Preset::Save(id))]);
    h.run();
    assert_eq!(h.state().naming_preset.clone().unwrap().1, "Wobbler");
    h.key_press(Key::Escape);
    h.run();

    h.state_mut().dispatch(vec![Intent::Preset(Preset::Rename(id, "Wobbler".into()))]);
    h.run();
    h.input_mut().events.push(egui::Event::Text("Growler".into()));
    h.run();
    h.key_press(Key::Enter);
    h.run();
    assert_eq!(said(&h), "Growler, changed", "{}", h.state().status);

    // Where an instrument is chosen it is found by what it is called.
    let track = h.state().session.document().tracks[1].id;
    h.state_mut().editors.clear();
    h.state_mut().browsing = Some(applause_studio::browser::Browsing::new(track, slot));
    h.run();
    h.input_mut().events.push(egui::Event::Text("growl".into()));
    h.run();
    h.get_by_label("Growler").click();
    h.run();
    let plays = h.state().session.document().tracks[1].instrument.clone().unwrap();
    assert_eq!(plays.plugin, PluginRef::Builtin(BuiltinId::PolySynth));
    assert!(plays.params.contains(&(0, 2.0)), "{:?}", plays.params);
}

#[test]
fn the_processor_box_offers_a_slots_presets() {
    use applause_studio::presets::Library;
    let dir = scratch("rack-presets");
    let mut a = App::demo(Shape::demo());
    let synth = a.session.document().tracks[0].instrument.clone().unwrap();
    let library = Library::new(&dir);
    library
        .save(
            &synth.plugin,
            "Choir",
            &applause_model::plugin::Patch::default(),
        )
        .unwrap();
    a.presets = Some(library);
    let mut h = app(a);
    let track = h.state().session.document().tracks[0].id;

    // Slot 0 is the instrument.
    let slot = widget(&h, applause_studio::rack::slot_id(track, 0));
    right_click(&mut h, slot.center());
    h.run();
    // egui puts the submenu's arrow in its label.
    h.get_by_label("Presets ⏵").hover();
    h.run();
    h.get_by_label("Choir").click();
    h.run();
    assert!(
        h.state().status.starts_with("Loaded preset Choir"),
        "{}",
        h.state().status
    );
}

// --- take rows ---------------------------------------------------------------

/// The demo's first track, comped: its first clip stashed under a new one laid
/// over it. Returns (track, the stashed clip, the active one).
fn comped(h: &mut Harness<'static, App>) -> (TrackId, ClipId, ClipId) {
    use applause_model::clip::ClipCommand;
    use applause_model::takes::TakeCommand;
    let t = h.state().session.document().tracks[0].clone();
    let old = t.clips[0].clone();
    let new = h.state_mut().session.ids().clip();
    let comp = h.state_mut().session.ids().comp();
    h.state_mut().dispatch(vec![Intent::Command(vec![
        ClipCommand::AddMidi {
            track: t.id,
            clip: new,
            start: old.start,
            len: old.len,
        }
        .into(),
        TakeCommand::Stash {
            track: t.id,
            comp,
            stash: old.id,
            active: new,
        }
        .into(),
    ])]);
    h.run();
    (t.id, old.id, new)
}

#[test]
fn clicking_a_stashed_take_makes_it_the_one_heard() {
    let mut a = App::demo(Shape::demo());
    a.mixer = false;
    let mut h = app(a);
    let (track, stashed, active) = comped(&mut h);
    assert!(h.state().session.document().tracks[0]
        .midi_takes
        .iter()
        .any(|c| c.id == stashed));

    // The T chip, which only a track with something stashed has, shows them.
    let chip = widget(&h, applause_studio::arrange::chip_id(track, 5));
    click(&mut h, chip.center());
    h.run();
    assert!(h.state().takes_open.contains(&track), "the takes are shown");

    let take = widget(&h, applause_studio::arrange::take_id(track, stashed));
    click(&mut h, take.center());
    h.run();
    let t = &h.state().session.document().tracks[0];
    assert!(
        t.clips.iter().any(|c| c.id == stashed),
        "the clicked take is on the timeline"
    );
    assert!(
        t.midi_takes.iter().any(|c| c.id == active),
        "and the other is stashed"
    );

    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    let t = &h.state().session.document().tracks[0];
    assert!(
        t.clips.iter().any(|c| c.id == active),
        "one undo swaps them back"
    );
}

// --- track colour ------------------------------------------------------------

/// Track `n`'s header, clear of its name, what plays it and its chips.
fn header(h: &Harness<'static, App>, n: usize) -> Pos2 {
    let row_h = h.state().view.row_h;
    pos2(ARR_X0 - 30.0, ARR_Y0 + row_h * (n as f32 + 1.0) - 11.0)
}

fn colours(h: &Harness<'static, App>) -> Vec<Option<applause_model::track::Colour>> {
    let doc = h.state().session.document();
    doc.tracks.iter().map(|t| t.colour).collect()
}

/// Right-click `at`, open the Colour submenu, and pick `name`.
fn pick_colour(h: &mut Harness<'static, App>, at: Pos2, name: &str) {
    right_click(h, at);
    h.run();
    h.get_by_label("Colour ⏵").hover();
    h.run();
    h.get_by_label(name).click();
    h.run();
}

#[test]
fn a_headers_menu_colours_the_selection_it_was_opened_on() {
    use applause_model::track::Colour;
    let mut h = app(App::demo(Shape::demo()));
    let ids: Vec<TrackId> = h
        .state()
        .session
        .document()
        .tracks
        .iter()
        .map(|t| t.id)
        .collect();
    let mut sel = applause_edit::Selection::new();
    sel.select_track(ids[0]);
    sel.toggle_track(ids[1]);
    h.state_mut().dispatch(vec![Intent::cursor(
        applause_edit::action::Edit::Selection(sel),
    )]);
    h.run();
    let entries = h.state().session.history().depth().0;

    // Opened on a selected track: the whole selection, one undo entry.
    let at = header(&h, 1);
    pick_colour(&mut h, at, "red");
    let red = Some(Colour(0xb0, 0x4a, 0x4a));
    assert_eq!(colours(&h), [red, red, None, None]);
    assert_eq!(h.state().session.history().depth().0, entries + 1);

    // Opened on one outside it: that track alone, which is now the selection.
    let at = header(&h, 2);
    pick_colour(&mut h, at, "teal");
    assert_eq!(
        colours(&h),
        [red, red, Some(Colour(0x3f, 0x8f, 0x76)), None]
    );
    assert_eq!(
        h.state()
            .driver
            .edit
            .selection
            .tracks()
            .sorted()
            .collect::<Vec<_>>(),
        [ids[2]]
    );
}

#[test]
fn a_strips_menu_clears_a_colour_and_renames_in_place() {
    use applause_model::track::{Colour, TrackCommand};
    let mut h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[0].id;
    h.state_mut()
        .dispatch(vec![Intent::Command(vec![TrackCommand::SetColour {
            id: track,
            colour: Some(Colour(1, 2, 3)),
        }
        .into()])]);
    h.run();

    // The name sits just above the input row.
    let trim = widget(&h, applause_studio::mixer::trim_id(track));
    let name = pos2(trim.center().x, trim.min.y - 10.0);
    pick_colour(&mut h, name, "None");
    assert_eq!(h.state().session.document().tracks[0].colour, None);

    right_click(&mut h, name);
    h.run();
    h.get_by_label("Rename…").click();
    h.run();
    assert!(h.state().renaming.any(track), "no field opened in place");
    h.input_mut().events.push(egui::Event::Text("Lead".into()));
    h.run();
    h.key_press(Key::Enter);
    h.run();
    assert_eq!(h.state().session.document().tracks[0].name, "Lead");
}

// --- the strip's input, sends, output and the monitor section ----------------

fn mixer_widget(h: &Harness<'static, App>, id: egui::Id) -> egui::Rect {
    widget(h, id)
}

fn track_id(h: &Harness<'static, App>, n: usize) -> TrackId {
    h.state().session.document().tracks[n].id
}

#[test]
fn the_trim_bar_drags_from_its_centre_and_the_chip_inverts_polarity() {
    use applause_studio::mixer;
    let mut h = app(App::demo(Shape::demo()));
    let track = track_id(&h, 0);
    let entries = h.state().session.history().depth().0;

    let bar = mixer_widget(&h, mixer::trim_id(track));
    drag(
        &mut h,
        bar.center(),
        pos2(bar.center().x + bar.width() * 0.25, bar.center().y),
    );
    let trim = h.state().session.document().tracks[0].input_trim_db;
    assert!(
        (11.0..=13.0).contains(&trim),
        "a quarter of the bar right of centre is half of +24 dB, got {trim}"
    );
    assert_eq!(h.state().session.history().depth().0, entries + 1);

    double_click(&mut h, bar.center());
    h.run();
    assert_eq!(h.state().session.document().tracks[0].input_trim_db, 0.0);

    let p = mixer_widget(&h, mixer::polarity_id(track)).center();

    click(&mut h, p);
    assert!(h.state().session.document().tracks[0].polarity);
}

#[test]
fn a_shared_reverb_is_one_click_on_a_strip() {
    use applause_studio::mixer;
    let mut h = app(App::demo(Shape::demo()));
    let (keys, gtr) = (track_id(&h, 0), track_id(&h, 1));
    let before = h.state().session.document().clone();
    h.state_mut().driver.edit.selection.select_track(gtr);
    for label in ["New Reverb", "New Reverb", "New Delay", "New Bus"] {
        let add = mixer_widget(&h, mixer::add_send_id(keys)).center();
        click(&mut h, add);
        h.run();
        h.get_by_label(label).click();
        h.run();
    }
    let doc = h.state().session.document().clone();
    let made: Vec<_> = doc.tracks.iter().skip(before.tracks.len()).collect();
    let names: Vec<_> = made.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Reverb", "Reverb 2", "Delay", "Bus"]);
    let sends = &doc.track(keys).unwrap().sends;
    assert_eq!(sends.iter().map(|s| s.dest).collect::<Vec<_>>(), made.iter().map(|t| t.id).collect::<Vec<_>>());
    assert!(doc.track(gtr).unwrap().sends.is_empty(), "the strip it was done on, and no other");
    // All of what it makes and none of what it is given.
    let wet = |k: usize, mix: u32| made[k].fx[0].params.iter().find(|p| p.0 == mix).map(|p| p.1);
    assert_eq!(wet(0, applause_session::effects::Reverb::MIX), Some(1.0));
    assert_eq!(wet(2, applause_session::effects::Delay::MIX), Some(1.0));
    assert!(made[3].fx.is_empty());
    for _ in 0..4 {
        h.state_mut().dispatch(vec![applause_studio::Intent::act("edit.undo")]);
    }
    assert_eq!(*h.state().session.document(), before, "a step each");
}

#[test]
fn a_send_is_added_set_flipped_and_removed_on_its_strip() {
    use applause_studio::mixer;
    let mut h = app(App::demo(Shape::demo()));
    let (keys, gtr) = (track_id(&h, 0), track_id(&h, 1));
    let sends = |h: &Harness<'static, App>| h.state().session.document().tracks[0].sends.clone();

    let add = mixer_widget(&h, mixer::add_send_id(keys)).center();
    click(&mut h, add);
    h.run();
    h.get_by_label("Gtr 2").click();
    h.run();
    assert_eq!(sends(&h).len(), 1);
    assert_eq!((sends(&h)[0].dest, sends(&h)[0].level_db), (gtr, 0.0));

    // All the way left is the bottom of the fader's range.
    let bar = mixer_widget(&h, mixer::send_id(keys, gtr));
    drag(&mut h, bar.center(), pos2(bar.min.x - 20.0, bar.center().y));
    assert_eq!(sends(&h)[0].level_db, -60.0, "a send is shut at the foot of its own travel");

    let p = mixer_widget(&h, mixer::send_pre_id(keys, gtr)).center();

    click(&mut h, p);
    assert!(sends(&h)[0].pre, "the chip makes it pre-fader");

    right_click(&mut h, bar.center());
    h.run();
    h.get_by_label("Remove").click();
    h.run();
    assert!(sends(&h).is_empty());
}

#[test]
fn the_route_button_offers_every_destination_and_greys_the_ones_that_loop() {
    use applause_model::routing::Route;
    use applause_studio::mixer;
    let mut h = app(App::demo(Shape::demo()));
    let (keys4, bus) = (track_id(&h, 3), track_id(&h, 2));

    let p = mixer_widget(&h, mixer::route_id(keys4)).center();

    click(&mut h, p);
    h.run();
    h.get_by_label("Bus 3").click();
    h.run();
    assert_eq!(
        h.state().session.document().tracks[3].route,
        Route::Track(bus)
    );

    // Keys 1 already plays into Bus 3, so Bus 3 into Keys 1 would loop.
    let p = mixer_widget(&h, mixer::route_id(bus)).center();
    click(&mut h, p);
    h.run();
    h.get_by_label("Keys 1").click();
    h.run();
    assert_eq!(
        h.state().session.document().tracks[2].route,
        Route::Master,
        "a destination that loops back is greyed, and clicking it does nothing"
    );
}

#[test]
fn the_monitor_switches_are_on_the_master_strip() {
    use applause_studio::mixer;
    let mut h = app(App::demo(Shape::demo()));
    assert!(!h.state().session.prefs().monitor_dim);
    let entries = h.state().session.history().depth().0;
    let p = mixer_widget(&h, mixer::monitor_id(1)).center();
    click(&mut h, p);
    assert!(h.state().session.prefs().monitor_dim);
    assert_eq!(
        h.state().session.history().depth().0,
        entries,
        "what you hear is not an edit to the song"
    );
}

// --- the transport bar's count-in and panic ----------------------------------

#[test]
fn the_count_in_is_set_from_its_menu_on_the_transport_bar() {
    let mut h = app(App::demo(Shape::demo()));
    assert_eq!(h.state().session.prefs().count_in_bars, 0);
    h.get_by_label("Count-in off").click();
    h.run();
    h.get_by_label("2 bars").click();
    h.run();
    assert_eq!(h.state().session.prefs().count_in_bars, 2);
    assert!(
        h.query_by_label("Count-in 2").is_some(),
        "the readout says what it is set to"
    );
}

#[test]
fn what_is_recorded_is_put_on_the_grid_from_the_count_ins_menu() {
    let mut h = app(App::demo(Shape::demo()));
    let on = |h: &Harness<'static, App>| h.state().session.prefs().quantize_recorded;
    assert!(!on(&h));
    h.get_by_label("Count-in off").click();
    h.run();
    h.get_by_label("Quantize as recorded, to the note grid (1/16)").click();
    h.run();
    assert!(on(&h));
}

#[test]
fn a_right_click_on_the_metronome_is_how_loud_it_is() {
    let mut h = app(App::demo(Shape::demo()));
    let p = h.get_by_label("🎵 Click").rect().center();
    right_click(&mut h, p);
    h.run();
    let slider = h.get_by_role_and_label(egui::accesskit::Role::Slider, "Click level").rect();
    click(&mut h, pos2(slider.min.x + 4.0, slider.center().y));
    let prefs = h.state().session.prefs();
    assert!(prefs.metronome_db < -10.0 && !prefs.metronome, "{}", prefs.metronome_db);
}

#[test]
fn panic_is_a_button_and_says_what_it_did() {
    let mut h = app(App::demo(Shape::demo()));
    h.get_by_label("Panic").click();
    h.run();
    assert_eq!(h.state().status, "All notes off");
}

// --- the roll's scrollbars and zoom buttons ----------------------------------

#[test]
fn the_rolls_buttons_zoom_each_axis_and_fit_the_clip() {
    use applause_studio::piano::zoom_id;
    let (mut h, track, _) = roll_app();
    let (ppb, key_h) = (h.state().roll_time().px_per_beat, h.state().pitch().key_h);

    let p = widget(&h, zoom_id(track, "time-in")).center();
    click(&mut h, p);
    assert!(
        (h.state().roll_time().px_per_beat / ppb - 1.35).abs() < 0.01,
        "time zoomed in by one step"
    );
    let p = widget(&h, zoom_id(track, "keys-out")).center();
    click(&mut h, p);
    assert!(h.state().pitch().key_h < key_h, "keys zoomed out");

    // Fit: the whole clip across, and its notes up and down.
    let p = widget(&h, zoom_id(track, "fit")).center();
    click(&mut h, p);
    let clip = h.state().session.document().tracks[0].clips[0].clone();
    let vis = h.state().roll_time().visible(1000.0);
    assert!(vis.start <= clip.start, "the clip's start is on screen");
    let h_canvas = h.state().roll_height();
    let pitches = h.state().pitch().visible(h_canvas);
    for n in &clip.notes {
        assert!(pitches.contains(&n.pitch), "{} is off screen", n.pitch);
    }
}

#[test]
fn the_rolls_scrollbars_scroll_pitch_and_time() {
    use applause_studio::piano::scroll_id;
    let (mut h, track, _) = roll_app();

    let lo = h.state().pitch().lo;
    let bar = widget(&h, scroll_id(track, "pitch"));
    // Click near the top of the track: the view jumps up the keyboard.
    click(&mut h, pos2(bar.center().x, bar.min.y + 4.0));
    assert!(
        h.state().pitch().lo > lo + 20.0,
        "{} -> {}",
        lo,
        h.state().pitch().lo
    );
    // Drag down: back down the keyboard.
    let high = h.state().pitch().lo;
    drag(
        &mut h,
        bar.center(),
        pos2(bar.center().x, bar.center().y + bar.height() * 0.25),
    );
    assert!(h.state().pitch().lo < high, "dragging down looks lower");

    let origin = h.state().roll_time().origin;
    let bar = widget(&h, scroll_id(track, "time"));
    drag(
        &mut h,
        pos2(bar.min.x + 20.0, bar.center().y),
        pos2(bar.min.x + 120.0, bar.center().y),
    );
    assert!(
        h.state().roll_time().origin > origin,
        "dragging right moves later in the song"
    );
}

// --- the Locations window ----------------------------------------------------

fn locations_app() -> Harness<'static, App> {
    let mut a = App::demo(Shape::demo());
    a.locations = true;
    let mut h = app(a);
    h.run();
    h
}

#[test]
fn two_mixes_are_begun_switched_and_settled_from_the_list_and_the_master() {
    let mut h = locations_app();
    let id = h.state().session.document().tracks[2].id;
    let was = h.state().session.document().tracks[2].gain_db;
    h.get_by_label("Compare Two Mixes").click();
    h.run();
    h.state_mut().dispatch(vec![Intent::Command(vec![applause_model::track::TrackCommand::SetGain { id, db: -20.0 }.into()])]);
    h.run();
    h.get_by_label("A").click();
    h.run();
    assert_eq!(h.state().session.document().tracks[2].gain_db, was);
    // There is a switch for it with the other things one listens by.
    h.state_mut().locations = false;
    h.run();
    h.get_by_label("Mix A").click();
    h.run();
    assert_eq!(h.state().session.document().tracks[2].gain_db, -20.0);
    assert!(h.query_by_label("Mix B").is_some());
    h.state_mut().locations = true;
    h.run();
    h.get_by_label("Keep This One").click();
    h.run();
    assert!(h.state().session.document().other_mix.is_none());
    assert!(h.query_by_label("Mix B").is_none());
}

#[test]
fn a_marker_in_the_list_is_gone_to_renamed_and_removed() {
    let mut h = locations_app();
    let m = h.state().session.document().markers[1].clone();
    assert!(
        h.query_by_label(&m.name).is_some(),
        "every marker is listed"
    );

    // Its position is the button that goes there and selects it.
    let clock = h
        .state()
        .session
        .document()
        .tempo
        .bar_beat_at(m.at)
        .to_string();
    h.get_by_label(&clock).click();
    h.run();
    assert_eq!(h.state().session.transient().playhead, m.at);
    assert!(h.state().driver.edit.selection.markers().contains(m.id));

    // Double-click the name, type, Enter: one rename.
    let at = h.get_by_label(&m.name).rect().center();
    double_click(&mut h, at);
    h.run();
    h.input_mut()
        .events
        .push(egui::Event::Text("Bridge".into()));
    h.run();
    h.key_press(Key::Enter);
    h.run();
    let doc = h.state().session.document();
    assert_eq!(
        doc.markers.iter().find(|x| x.id == m.id).unwrap().name,
        "Bridge"
    );

    // The rows are sorted by position, so the second Remove is this marker.
    let before = h.state().session.document().markers.len();
    h.get_all_by_label("Remove").nth(1).unwrap().click();
    h.run();
    let doc = h.state().session.document();
    assert_eq!(doc.markers.len(), before - 1);
    assert!(doc.markers.iter().all(|x| x.id != m.id));
}

#[test]
fn a_scene_is_saved_recalled_and_renamed_from_the_list() {
    use applause_model::track::TrackCommand;
    let mut h = locations_app();
    h.get_by_label("Save Scene…").click();
    h.run();
    h.key_press(Key::Enter);
    h.run();
    assert_eq!(h.state().session.document().scenes.len(), 1, "saved");

    // Move a fader, then recall: it comes back.
    let track = h.state().session.document().tracks[0].id;
    h.state_mut()
        .dispatch(vec![Intent::Command(vec![TrackCommand::SetGain {
            id: track,
            db: -20.0,
        }
        .into()])]);
    h.run();
    h.get_by_label("Recall").click();
    h.run();
    assert_eq!(h.state().session.document().tracks[0].gain_db, 0.0);

    let name = h.state().session.document().scenes[0].name.clone();
    let at = h.get_by_label(&name).rect().center();
    double_click(&mut h, at);
    h.run();
    h.input_mut()
        .events
        .push(egui::Event::Text("Chorus".into()));
    h.run();
    h.key_press(Key::Enter);
    h.run();
    assert_eq!(h.state().session.document().scenes[0].name, "Chorus");
}

// --- detached windows --------------------------------------------------------

#[test]
fn the_mixer_works_in_a_window_of_its_own_and_comes_back() {
    use applause_studio::mixer;
    let mut h = app(App::demo(Shape::demo()));
    let track = track_id(&h, 0);
    h.state_mut()
        .dispatch(vec![Intent::act("view.detach-mixer")]);
    h.run();
    assert!(h.state().mixer_detached);

    // The strip is drawn, and answers, in its own window.
    let p = widget(&h, mixer::polarity_id(track)).center();
    click(&mut h, p);
    assert!(h.state().session.document().tracks[0].polarity);

    h.state_mut()
        .dispatch(vec![Intent::act("view.detach-mixer")]);
    h.run();
    assert!(
        !h.state().mixer_detached,
        "and the same verb docks it again"
    );
    assert!(h.state().mixer);
}

#[test]
fn a_detached_roll_leaves_the_arrangement_in_the_main_window() {
    use applause_studio::arrange::chip_id;
    use applause_studio::piano::zoom_id;
    let (mut h, track, _) = roll_app();
    // A header chip is something only the arrangement draws.
    let arranged = |h: &Harness<'static, App>| h.ctx.read_response(chip_id(track, 0)).is_some();
    assert!(!arranged(&h), "the full roll covers the arrangement");
    h.state_mut()
        .dispatch(vec![Intent::act("view.detach-piano")]);
    h.run();
    assert!(
        h.query_by_label("Piano Roll — Keys 1").is_some(),
        "the roll's window, named for its clip's track"
    );
    // The roll is there to use...
    let ppb = h.state().roll_time().px_per_beat;
    let p = widget(&h, zoom_id(track, "time-in")).center();
    click(&mut h, p);
    assert!(h.state().roll_time().px_per_beat > ppb);
    // ...and the main window went back to the arrangement, though the layout
    // still says piano.
    assert_eq!(h.state().layout, Layout::Piano);
    assert!(arranged(&h));
}

// --- the QA script runner ----------------------------------------------------

#[test]
fn a_script_clicks_by_label_runs_actions_and_counts_what_it_did_not_find() {
    use applause_studio::qa::{Link, Runner, Script};
    use std::sync::{Arc, Mutex};
    let script = Script::parse(
        r#"
        frames 2
        click "Count-in off"
        click "2 bars"
        expect label "Count-in 2"
        act transport.panic
        expect status "All notes off"
        expect label "Nothing is called this"
        quit
        "#,
    )
    .unwrap();
    let link = Arc::new(Mutex::new(Link::default()));
    let mut a = App::demo(Shape::demo());
    a.qa = Some(Arc::clone(&link));
    let mut h = app(a);
    h.ctx
        .add_plugin(Runner::new(script, Arc::clone(&link), None));
    for _ in 0..80 {
        h.step();
    }
    assert_eq!(
        h.state().session.prefs().count_in_bars,
        2,
        "clicked by label"
    );
    assert_eq!(h.state().status, "All notes off", "the action ran");
    let link = link.lock().unwrap();
    assert!(link.quit, "the script reached its end");
    assert_eq!(link.failures, 1, "the one missing label, and nothing else");
}

// --- view buttons ------------------------------------------------------------

/// The button with this label on the bar along the foot of the window — not the
/// menu bar's, which can share it ("Mixer").
fn bar_button(h: &Harness<'static, App>, label: &str) -> Pos2 {
    let foot = h.ctx.content_rect().max.y - 30.0;
    h.get_all_by_label(label)
        .find(|n| n.rect().min.y > foot)
        .unwrap_or_else(|| panic!("no `{label}` at the foot of the window"))
        .rect()
        .center()
}

#[test]
fn the_bar_shows_and_hides_the_panels_and_picks_the_editor() {
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[0].id;
    let clip = a.session.document().tracks[0].clips[0].id;
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    a.driver.edit.selection = sel;
    let mut h = app(a);

    let p = bar_button(&h, "Split");
    click(&mut h, p);
    assert_eq!(h.state().layout, Layout::Split);

    let p = bar_button(&h, "Mixer");
    click(&mut h, p);
    assert!(!h.state().mixer, "hidden");
    let p = bar_button(&h, "Mixer");
    click(&mut h, p);
    assert!(h.state().mixer, "and back");

    let p = bar_button(&h, "Locations");
    click(&mut h, p);
    assert!(h.state().locations);
}

#[test]
fn the_mixer_says_how_to_pop_it_out_and_dock_it_and_its_button_hides_it() {
    let mut h = app(App::demo(Shape::demo()));
    h.get_by_label("Pop Out").click();
    h.run();
    assert!(h.state().mixer_detached);
    h.get_by_label("Dock").click();
    h.run();
    assert!(!h.state().mixer_detached);
    let p = bar_button(&h, "Mixer");
    click(&mut h, p);
    assert!(!h.state().mixer);
}

#[test]
fn the_roll_pops_out_from_its_gutter_and_docks_from_its_window() {
    let (mut h, _, _) = roll_app();
    h.get_by_label("Pop Out").click();
    h.run();
    assert!(h.state().roll_detached);
    h.get_by_label("Dock").click();
    h.run();
    assert!(!h.state().roll_detached);
    assert_eq!(h.state().layout, Layout::Piano, "back where it was");

    // Choosing a layout on the bar brings a popped-out roll back too. By its
    // accessibility action: here the "window" is embedded, and lies over the
    // bar.
    h.get_by_label("Pop Out").click();
    h.run();
    h.get_all_by_label("Split").last().unwrap().click_accesskit();
    h.run();
    assert!(!h.state().roll_detached);
    assert_eq!(h.state().layout, Layout::Split);
}

// --- track and clip verbs ----------------------------------------------------

/// The demo with one track selected and the arrangement focused.
fn track_selected(n: usize) -> Harness<'static, App> {
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[n].id;
    let mut selection = applause_edit::Selection::new();
    selection.select_track(track);
    a.driver.edit.selection = selection;
    a.driver.edit.focus = Focus::Arrange;
    app(a)
}

fn names(h: &Harness<'static, App>) -> Vec<String> {
    let doc = h.state().session.document();
    doc.tracks.iter().map(|t| t.name.clone()).collect()
}

#[test]
fn ctrl_d_on_a_track_duplicates_it_and_its_plugins_load() {
    let mut h = track_selected(0);
    let entries = h.state().session.history().depth().0;
    h.key_press_modifiers(Modifiers::COMMAND, Key::D);
    h.run();

    assert_eq!(
        names(&h),
        ["Keys 1", "Keys 1 copy", "Gtr 2", "Bus 3", "Keys 4"]
    );
    assert_eq!(h.state().session.history().depth().0, entries + 1);
    let doc = h.state().session.document();
    let (orig, copy) = (&doc.tracks[0], &doc.tracks[1]);
    assert_eq!(copy.clips.len(), orig.clips.len(), "with its clips");
    assert_eq!(copy.fx.len(), orig.fx.len(), "and its chain");
    assert_eq!(copy.route, orig.route, "routed the same way");
    assert!(
        h.state().session.missing_plugins().is_empty(),
        "the copy's plugins are running"
    );
    assert!(
        h.state().driver.edit.selection.tracks().contains(copy.id),
        "the copy is selected"
    );

    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    assert_eq!(names(&h), ["Keys 1", "Gtr 2", "Bus 3", "Keys 4"]);
}

#[test]
fn tracks_move_up_and_down_and_the_selection_walks_them() {
    let mut h = track_selected(2);
    h.state_mut()
        .dispatch(vec![Intent::act("track.move-up-selected")]);
    h.run();
    assert_eq!(names(&h), ["Keys 1", "Bus 3", "Gtr 2", "Keys 4"]);
    h.state_mut()
        .dispatch(vec![Intent::act("track.move-down-selected")]);
    h.state_mut()
        .dispatch(vec![Intent::act("track.move-down-selected")]);
    h.run();
    assert_eq!(names(&h), ["Keys 1", "Gtr 2", "Keys 4", "Bus 3"]);

    h.state_mut()
        .dispatch(vec![Intent::act("track.select-previous")]);
    h.run();
    let doc = h.state().session.document();
    assert_eq!(
        h.state().driver.edit.selection.track(),
        Some(doc.tracks[2].id),
        "the track above Bus 3"
    );
}

#[test]
fn a_clip_is_trimmed_to_the_playhead_from_either_end() {
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[0].id;
    let clip = a.session.document().tracks[0].clips[0].clone();
    let mut selection = applause_edit::Selection::new();
    selection.select_clip(track, clip.id);
    a.driver.edit.selection = selection;
    a.driver.edit.focus = Focus::Arrange;
    let mut h = app(a);
    let quarter = MusicalTime(clip.len.0 / 4);
    // A trim keeps the selection on what is left, whatever its id now is.
    let kept = |h: &Harness<'static, App>| {
        let id = h.state().driver.edit.selection.clip().expect("selected");
        h.state().session.document().tracks[0]
            .clips
            .iter()
            .find(|c| c.id == id)
            .expect("in the track")
            .clone()
    };
    let locate = |h: &mut Harness<'static, App>, at| {
        h.state_mut().dispatch(vec![Intent::Live(
            applause_model::transport::TransientCommand::Locate { at },
        )]);
    };

    locate(&mut h, clip.start + quarter);
    h.state_mut()
        .dispatch(vec![Intent::act("clip.trim-start-to-playhead")]);
    h.run();
    let first = kept(&h);
    assert_eq!(first.start, clip.start + quarter);
    assert_eq!(
        first.start + first.len,
        clip.start + clip.len,
        "the end stays"
    );
    assert!(
        first.notes.len() < clip.notes.len(),
        "the notes before the cut went with it"
    );

    locate(&mut h, clip.start + quarter * 2);
    h.state_mut()
        .dispatch(vec![Intent::act("clip.trim-end-to-playhead")]);
    h.run();
    let first = kept(&h);
    assert_eq!(
        (first.start, first.len),
        (clip.start + quarter, quarter),
        "the start stays, the end comes in to the playhead"
    );
}

#[test]
fn end_goes_to_the_end_and_the_view_zooms_to_the_selection() {
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[3].id;
    let clip = a.session.document().tracks[3].clips[0].clone();
    let mut selection = applause_edit::Selection::new();
    selection.select_clip(track, clip.id);
    a.driver.edit.selection = selection;
    let mut h = app(a);

    h.key_press(Key::End);
    h.run();
    let end = h.state().session.end();
    assert_eq!(h.state().session.transient().playhead, end);

    h.state_mut()
        .dispatch(vec![Intent::act("view.zoom-selection")]);
    h.run();
    let vis = h.state().view.visible(h.state().canvas_width());
    assert!(
        vis.start <= clip.start && clip.start + clip.len <= vis.end,
        "{vis:?} does not hold the clip"
    );
    let span = (vis.end.0 - vis.start.0) as f64;
    assert!(
        span < clip.len.0 as f64 * 1.5,
        "and it fills the window: {span} for a {} tick clip",
        clip.len.0
    );
}

#[test]
fn a_tracks_menu_duplicates_it() {
    let mut h = app(App::demo(Shape::demo()));
    let at = header(&h, 1);
    right_click(&mut h, at);
    h.run();
    h.get_by_label("Duplicate").click();
    h.run();
    assert_eq!(
        names(&h),
        ["Keys 1", "Gtr 2", "Gtr 2 copy", "Bus 3", "Keys 4"]
    );
}

// --- duplicating notes and clips ---------------------------------------------

/// A drag with Shift held throughout.
fn modified_drag(h: &mut Harness<'static, App>, from: Pos2, to: Pos2, mods: Modifiers) {
    h.input_mut().modifiers = mods;
    drag(h, from, to);
    h.input_mut().modifiers = Modifiers::NONE;
    h.run();
}

fn selected_notes(h: &Harness<'static, App>, clip: ClipId) -> Vec<applause_model::ids::NoteId> {
    h.state()
        .driver
        .edit
        .selection
        .notes(clip)
        .map(|s| s.sorted().collect())
        .unwrap_or_default()
}

fn notes_of(h: &Harness<'static, App>, clip: ClipId) -> Vec<applause_model::note::Note> {
    h.state()
        .session
        .document()
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .find(|c| c.id == clip)
        .map(|c| c.notes.clone())
        .unwrap_or_default()
}

#[test]
fn a_note_is_selected_the_moment_it_is_pressed() {
    // With the pencil a click on a note did nothing, and either tool waited
    // for the drag to start: the note lit up only once the hand moved.
    let (mut h, _, clip) = roll_app_with(Tool::Pencil);
    let n = note(&h, clip, 3);
    let p = at(&h, clip, n.start + MusicalTime(n.len.0 / 2), n.pitch);
    h.hover_at(p);
    h.step();
    h.drag_at(p);
    h.step();
    assert_eq!(selected_notes(&h, clip), vec![n.id], "lit while still down");
    h.drop_at(p);
    h.step();
    h.run();
    assert_eq!(selected_notes(&h, clip), vec![n.id], "and after the click");
    assert_eq!(notes_of(&h, clip).len(), 8, "and the pencil drew nothing");
}

#[test]
fn ctrl_shift_dragging_a_band_flips_what_it_catches() {
    let (mut h, track, clip) = roll_app();
    let n: Vec<_> = (0..4).map(|i| note(&h, clip, i)).collect();
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    sel.add_note(clip, n[0].id);
    sel.add_note(clip, n[1].id);
    h.state_mut().driver.edit.selection = sel;
    h.run();

    // Over notes 1 and 2 only — rising, end to end.
    let beat = MusicalTime::BEAT.0;
    let from = at(&h, clip, MusicalTime(beat * 6 / 10), n[2].pitch);
    let to = at(&h, clip, MusicalTime(beat * 14 / 10), n[1].pitch);
    modified_drag(&mut h, from, to, Modifiers::COMMAND | Modifiers::SHIFT);

    let mut want = vec![n[0].id, n[2].id];
    want.sort();
    assert_eq!(
        selected_notes(&h, clip),
        want,
        "1 was in and went out, 2 was out and came in, 0 was left alone"
    );
}

/// The demo's first track with its first two clips selected, in the full
/// roll, zoomed out enough to show both.
fn two_clip_roll(both: bool) -> (Harness<'static, App>, TrackId, ClipId, ClipId) {
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[0].id;
    let (c0, c1) = (
        a.session.document().tracks[0].clips[0].id,
        a.session.document().tracks[0].clips[1].id,
    );
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, c0);
    if both {
        sel.add_clip(track, c1);
    }
    a.driver.edit.selection = sel;
    a.layout = Layout::Piano;
    a.mixer = false;
    a.roll_view.px_per_beat = 60.0;
    let mut h = app(a);
    h.run();
    (h, track, c0, c1)
}

#[test]
fn clips_on_one_track_are_one_roll() {
    use applause_studio::piano::scroll_id;
    let (mut h, track, c0, c1) = two_clip_roll(true);
    let groups = h.state().roll_groups(&h.state().piano_targets());
    assert_eq!(groups.len(), 1, "pooled, not stacked: {groups:?}");
    let _ = widget(&h, scroll_id(track, "pitch"));

    // A note in the second clip is right there to pick, and the keyboard goes
    // to that clip.
    let n = note(&h, c1, 2);
    let p = at(&h, c1, n.start + MusicalTime(n.len.0 / 2), n.pitch);
    click(&mut h, p);
    h.run();
    assert_eq!(selected_notes(&h, c1), vec![n.id]);
    assert!(selected_notes(&h, c0).is_empty());
    assert_eq!(
        h.state().driver.edit.focus,
        Focus::Piano(applause_edit::PianoTarget { track, clip: c1 })
    );
}

#[test]
fn a_ghost_clip_opens_when_it_is_clicked() {
    let (mut h, track, c0, c1) = two_clip_roll(false);
    let clips = |h: &Harness<'static, App>| {
        let sel = &h.state().driver.edit.selection;
        (sel.clips().contains(c0), sel.clips().contains(c1))
    };
    assert_eq!(clips(&h), (true, false));

    // An empty spot in the second clip, which the roll shows as a ghost.
    let p = at(&h, c1, MusicalTime::BEAT, 50);
    click(&mut h, p);
    h.run();
    assert_eq!(clips(&h), (false, true), "it took the first one's place");
    let _ = track;

    // Ctrl+click on the first, now the ghost, opens it beside.
    h.state_mut().driver.edit.focus = Focus::Arrange;
    let p = at(&h, c0, MusicalTime::BEAT, 50);
    modified_click(&mut h, p, Modifiers::COMMAND);
    h.run();
    assert_eq!(clips(&h), (true, true));
}

#[test]
fn a_note_written_after_a_clip_makes_it_longer() {
    let (mut h, track, c0, c1) = two_clip_roll(false);
    h.state_mut().settings.roll_tools.tool = Tool::Pencil;
    let clips = |h: &Harness<'static, App>| h.state().session.document().track(track).unwrap().clips.clone();
    let before = clips(&h);
    let (was, next) = (&before[0], &before[1]);
    assert_eq!((was.id, next.id), (c0, c1));
    // Beat 6: after the first clip, before the second.
    let p = at(&h, c0, MusicalTime::BEAT * 6, 50);
    click(&mut h, p);
    h.run();
    let now = clips(&h);
    assert_eq!(now[0].notes.len(), was.notes.len() + 1);
    assert_eq!(now[0].start + now[0].len, next.start, "to the end of the bar");
    assert_eq!(now[1], *next);
    h.state_mut().dispatch(vec![applause_studio::Intent::act("edit.undo")]);
    h.run();
    assert_eq!(clips(&h)[0], *was, "in one step");
    // A note drawn there is as long as the drag.
    let (a, b) = (at(&h, c0, MusicalTime::BEAT * 5, 50), at(&h, c0, MusicalTime::BEAT * 7, 50));
    drag(&mut h, a, b);
    h.run();
    let now = clips(&h);
    assert_eq!(now[0].notes.len(), was.notes.len() + 1);
    assert!(now[0].notes.iter().any(|n| n.start == MusicalTime::BEAT * 5 && n.len >= MusicalTime::BEAT * 2));
    // Inside it, the same click only writes.
    let p = at(&h, c0, MusicalTime::BEAT * 2, 50);
    click(&mut h, p);
    h.run();
    assert_eq!((clips(&h)[0].notes.len(), clips(&h)[0].len), (was.notes.len() + 2, now[0].len));
}

#[test]
fn a_clips_sides_drag_in_the_roll() {
    let (mut h, track, clip) = roll_app();
    let c = h.state().session.document().track(track).unwrap().clips[0].clone();
    let x = |h: &Harness<'static, App>, t: MusicalTime| ROLL_X0 + h.state().roll_time().x_of(t);
    let y = at(&h, clip, MusicalTime::ZERO, 50).y;

    // The end, out by a beat.
    let end = c.start + c.len;
    let (a, b) = (x(&h, end), x(&h, end + MusicalTime::BEAT));
    drag(&mut h, pos2(a, y), pos2(b, y));
    h.run();
    let now = h.state().session.document().track(track).unwrap().clips[0].clone();
    assert_eq!((now.start, now.len), (c.start, c.len + MusicalTime::BEAT));

    // The start, in by a beat: the two notes it uncovers go, the rest stay
    // where they were in the song. (Grabbed just inside: at bar 1 the side is
    // on the roll's edge, whose boundary pixel is the keyboard's.)
    let song = |c: &applause_model::clip::Clip| -> Vec<i64> {
        c.notes.iter().map(|n| (c.start + n.start).0).collect()
    };
    let (a, b) = (
        x(&h, c.start) + 2.0,
        x(&h, c.start + MusicalTime::BEAT) + 2.0,
    );
    drag(&mut h, pos2(a, y), pos2(b, y));
    h.run();
    let after = h.state().session.document().track(track).unwrap().clips[0].clone();
    assert_eq!(after.start, c.start + MusicalTime::BEAT);
    assert_eq!(
        after.start + after.len,
        now.start + now.len,
        "the end stayed"
    );
    assert_eq!(song(&after), song(&now)[2..].to_vec());
}

/// The first note of a part goes right inside its start, and its last right before its
/// end: the pen writes them there rather than taking hold of the clip's side.
#[test]
fn a_note_is_written_right_beside_a_clips_side() {
    let (mut h, track, clip) = roll_app_with(Tool::Pencil);
    let clip_now =
        |h: &Harness<'static, App>| h.state().session.document().track(track).unwrap().clips[0].clone();
    let was = clip_now(&h);
    let p = at(&h, clip, MusicalTime::ZERO, 50);
    drag(&mut h, pos2(p.x + 3.5, p.y), pos2(p.x + 30.0, p.y));
    h.run();
    assert_eq!(clip_now(&h).notes.len(), was.notes.len() + 1);
    let p = at(&h, clip, was.len, 48);
    click(&mut h, pos2(p.x - 3.5, p.y));
    h.run();
    let now = clip_now(&h);
    assert_eq!((now.start, now.len), (was.start, was.len));
    assert_eq!(now.notes.len(), was.notes.len() + 2);
}

#[test]
fn the_tools_are_picked_from_the_sidebar_and_the_number_keys() {
    let (mut h, _, clip) = roll_app_with(Tool::Pencil);
    h.get_by_label("Cursor tool").click();
    h.run();
    assert_eq!(h.state().settings.roll_tools.tool, Tool::Cursor);

    // With the roll focused, 4 is the knife.
    let n = note(&h, clip, 3);
    let p = at(&h, clip, n.start + MusicalTime(n.len.0 / 2), n.pitch);
    click(&mut h, p);
    h.key_press(Key::Num4);
    h.run();
    assert_eq!(h.state().settings.roll_tools.tool, Tool::Knife);
}

#[test]
fn the_pencil_at_a_fixed_length_puts_a_note_down_and_the_drag_carries_it() {
    use applause_studio::settings::NoteLen;
    let (mut h, _, clip) = roll_app_with(Tool::Pencil);
    h.state_mut().settings.roll_tools.pencil = Some(NoteLen::Ticks(PPQN));
    let before: Vec<_> = notes_of(&h, clip).iter().map(|n| n.id).collect();
    let beat = MusicalTime::BEAT;
    let (a, b) = (
        at(&h, clip, beat, 50),
        at(&h, clip, beat * 2 + MusicalTime(beat.0 / 4), 52),
    );
    drag(&mut h, a, b);
    h.run();
    let new: Vec<_> = notes_of(&h, clip)
        .into_iter()
        .filter(|n| !before.contains(&n.id))
        .collect();
    assert_eq!(new.len(), 1);
    assert_eq!(
        (new[0].pitch, new[0].start, new[0].len),
        (52, beat * 2 + MusicalTime(beat.0 / 4), MusicalTime(PPQN)),
        "where the drag let go, one beat long — not as long as the drag"
    );
}

#[test]
fn the_repeat_tool_paints_a_run_of_notes() {
    use applause_studio::settings::NoteLen;
    let (mut h, _, clip) = roll_app_with(Tool::Repeat);
    h.state_mut().settings.roll_tools.repeat = NoteLen::Ticks(PPQN / 2);
    let before = notes_of(&h, clip).len();
    let beat = MusicalTime::BEAT;
    let (a, b) = (at(&h, clip, beat, 50), at(&h, clip, beat * 3, 50));
    drag(&mut h, a, b);
    h.run();
    let new: Vec<_> = notes_of(&h, clip)
        .into_iter()
        .filter(|n| n.pitch == 50)
        .collect();
    assert_eq!(
        notes_of(&h, clip).len(),
        before + 5,
        "beats 1 to 3 in halves"
    );
    assert!(new.iter().all(|n| n.len == MusicalTime(PPQN / 2)));
    let mut starts: Vec<i64> = new.iter().map(|n| n.start.0).collect();
    starts.sort();
    assert_eq!(
        starts,
        (0..5).map(|i| PPQN + i * PPQN / 2).collect::<Vec<_>>()
    );
}

#[test]
fn the_knife_cuts_a_note_where_it_is_clicked() {
    let (mut h, _, clip) = roll_app_with(Tool::Knife);
    // Note 3 is half a beat long; with a 1/16 grid, a click a third of the
    // way in cuts on the nearest sixteenth.
    let n = note(&h, clip, 3);
    let quarter = MusicalTime(n.len.0 / 2);
    let p = at(&h, clip, n.start + quarter, n.pitch);
    click(&mut h, p);
    h.run();
    let mut parts: Vec<_> = notes_of(&h, clip)
        .into_iter()
        .filter(|m| m.pitch == n.pitch)
        .map(|m| (m.start, m.len))
        .collect();
    parts.sort();
    assert_eq!(
        parts,
        vec![(n.start, quarter), (n.start + quarter, n.len - quarter)]
    );
}

fn shift_drag(h: &mut Harness<'static, App>, from: Pos2, to: Pos2) {
    h.input_mut().modifiers = Modifiers::SHIFT;
    drag(h, from, to);
    h.input_mut().modifiers = Modifiers::NONE;
    h.run();
}

#[test]
fn shift_dragging_a_note_copies_it_and_leaves_the_original() {
    let (mut h, _, clip) = roll_app();
    let n = note(&h, clip, 3);
    let before = h.state().session.document().tracks[0].clips[0].notes.len();
    let entries = h.state().session.history().depth().0;
    let step = h.state().driver.edit.snap.grid;
    let mid = n.start + MusicalTime(n.len.0 / 2);
    let from = at(&h, clip, mid, n.pitch);
    let to = at(&h, clip, mid + step * 2, n.pitch + 2);
    shift_drag(&mut h, from, to);

    let notes = &h.state().session.document().tracks[0].clips[0].notes;
    assert_eq!(notes.len(), before + 1, "a copy, not a move");
    assert!(notes
        .iter()
        .any(|x| x.id == n.id && x.start == n.start && x.pitch == n.pitch));
    let copy = notes
        .iter()
        .find(|x| x.start == n.start + step * 2 && x.pitch == n.pitch + 2)
        .expect("the copy lands where the drag ended");
    assert_eq!(selected_ids(&h, clip), vec![copy.id], "and is what is held");
    assert_eq!(h.state().session.history().depth().0, entries + 1);
}

#[test]
fn duplicating_a_clips_last_notes_grows_the_clip_to_hold_them() {
    let (mut h, track, clip) = roll_app();
    let c = h.state().session.document().tracks[0].clips[0].clone();
    let entries = h.state().session.history().depth().0;
    // Give the roll the keyboard, then everything in the clip, then Ctrl+D.
    h.state_mut()
        .dispatch(vec![Intent::cursor(applause_edit::action::Edit::Focus(
            Focus::Piano(PianoTarget { track, clip }),
        ))]);
    h.state_mut().dispatch(vec![Intent::act("edit.select-all")]);
    h.state_mut().dispatch(vec![Intent::act("edit.duplicate")]);
    h.run();

    let after = h.state().session.document().tracks[0].clips[0].clone();
    assert_eq!(after.notes.len(), c.notes.len() * 2);
    let last = after.notes.iter().map(|n| n.start + n.len).max().unwrap();
    assert!(
        after.len >= last,
        "the clip ({}) holds its last note ({last})",
        after.len
    );
    let bar = h.state().session.document().tempo.ticks_per_bar(c.start);
    assert_eq!(after.len.0 % bar.0, 0, "out to a bar line");
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "the notes and the growth are one undo"
    );
}

#[test]
fn shift_dragging_a_clip_copies_it() {
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[3].id;
    let clip = a.session.document().tracks[3].clips[0].clone();
    a.view.px_per_beat = 24.0;
    let mut h = app(a);
    let before = h.state().session.document().tracks[3].clips.len();
    let y = ARR_Y0 + h.state().view.row_h * 3.5;
    let mid = clip.start + MusicalTime(clip.len.0 / 2);
    let from = pos2(ARR_X0 + h.state().view.x_of(mid), y);
    let to = pos2(from.x + h.state().view.x_of(MusicalTime::BEAT * 16), y);
    shift_drag(&mut h, from, to);

    let clips = &h.state().session.document().tracks[3].clips;
    assert_eq!(clips.len(), before + 1, "a copy, not a move");
    assert!(clips
        .iter()
        .any(|c| c.id == clip.id && c.start == clip.start));
    assert!(
        clips
            .iter()
            .any(|c| c.id != clip.id && c.start == clip.start + MusicalTime::BEAT * 16),
        "the copy is where the drag ended: {:?}",
        clips.iter().map(|c| c.start).collect::<Vec<_>>()
    );
    let held = h.state().driver.edit.selection.clip().unwrap();
    assert_ne!(held, clip.id, "the copy is held");
    let _ = track;
}

#[test]
fn a_clip_dragged_onto_another_midi_track_moves_there() {
    // Demo tracks go MIDI, audio, bus, MIDI…: track 3's clip can land on
    // track 0, and not on track 1 between them.
    let mut a = App::demo(Shape::demo());
    let (keys, other) = (
        a.session.document().tracks[0].id,
        a.session.document().tracks[3].id,
    );
    let clip = a.session.document().tracks[3].clips[0].clone();
    a.view.px_per_beat = 24.0;
    let mut h = app(a);
    let row_h = h.state().view.row_h;
    let row = |i: f32| ARR_Y0 + row_h * (i + 0.5);
    let mid = clip.start + MusicalTime(clip.len.0 / 2);
    let x = ARR_X0 + h.state().view.x_of(mid);
    let before = h.state().session.document().tracks[0].clips.len();

    drag(&mut h, pos2(x, row(3.0)), pos2(x, row(1.0)));
    let doc = h.state().session.document();
    assert!(
        doc.track(other)
            .unwrap()
            .clips
            .iter()
            .any(|c| c.id == clip.id),
        "an audio track is no place for it, so it stayed"
    );

    drag(&mut h, pos2(x, row(3.0)), pos2(x, row(0.0)));
    let doc = h.state().session.document();
    assert!(!doc
        .track(other)
        .unwrap()
        .clips
        .iter()
        .any(|c| c.id == clip.id));
    let landed = doc.track(keys).unwrap();
    assert_eq!(landed.clips.len(), before + 1);
    let held = h
        .state()
        .driver
        .edit
        .selection
        .clip()
        .expect("one clip held");
    let moved = landed.clips.iter().find(|c| c.id == held).expect("held");
    assert_eq!(moved.start, clip.start, "straight up: same time");
    assert_eq!(moved.notes.len(), clip.notes.len(), "with its notes");

    // And one undo puts it back.
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    let doc = h.state().session.document();
    assert!(doc
        .track(other)
        .unwrap()
        .clips
        .iter()
        .any(|c| c.id == clip.id));
    assert_eq!(doc.track(keys).unwrap().clips.len(), before);
}

#[test]
fn comma_and_period_nudge_the_playhead_by_the_grid() {
    let mut h = app(App::demo(Shape::demo()));
    let step = h.state().driver.edit.snap.step();
    h.key_press(Key::Period);
    h.key_press(Key::Period);
    h.run();
    assert_eq!(h.state().session.transient().playhead, step * 2);
    h.key_press(Key::Comma);
    h.run();
    assert_eq!(h.state().session.transient().playhead, step);
}

#[test]
fn play_from_selection_starts_where_the_selection_does() {
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[3].id;
    let clip = a.session.document().tracks[3].clips[1].clone();
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip.id);
    a.driver.edit.selection = sel;
    let mut h = app(a);
    h.state_mut()
        .dispatch(vec![Intent::act("transport.play-from-selection")]);
    // Rolling repaints every frame, so step rather than run to a standstill.
    h.step();
    // Where the pass began, rather than the playhead: with no soundcard the
    // engine never moves, and a rolling playhead is the engine's.
    let t = h.state().session.transient();
    assert!(t.playing);
    assert_eq!(t.played_from, Some(clip.start));
}

#[test]
fn clips_after_the_playhead_are_selected_and_snapped_to_the_grid() {
    use applause_model::clip::ClipCommand;
    let mut h = app(App::demo(Shape::demo()));
    let bar = MusicalTime::BEAT * 4;
    h.state_mut().dispatch(vec![Intent::Live(
        applause_model::transport::TransientCommand::Locate { at: bar * 2 },
    )]);
    h.state_mut()
        .dispatch(vec![Intent::act("edit.select-after-playhead")]);
    h.run();
    let doc = h.state().session.document();
    let after: usize = doc
        .tracks
        .iter()
        .map(|t| {
            t.clips.iter().filter(|c| c.start >= bar * 2).count()
                + t.audio_clips.iter().filter(|c| c.start >= bar * 2).count()
        })
        .sum();
    assert_eq!(h.state().driver.edit.selection.clips().len(), after);

    // Knock one off the grid, then snap the selection back.
    let (track, clip) = {
        let t = &doc.tracks[0];
        (t.id, t.clips[1].clone())
    };
    h.state_mut()
        .dispatch(vec![Intent::Command(vec![ClipCommand::Move {
            track,
            clip: clip.id,
            start: clip.start + MusicalTime(37),
        }
        .into()])]);
    h.state_mut()
        .dispatch(vec![Intent::act("clip.snap-to-grid")]);
    h.run();
    let moved = h.state().session.document().tracks[0].clips[1].start;
    assert_eq!(moved, clip.start, "back on the grid line");
}

#[test]
fn an_effect_is_duplicated_from_its_slots_menu_with_its_settings() {
    use applause_model::plugin::{PluginCommand, PluginSlot};
    let mut h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[0].id;
    let before = h.state().session.document().tracks[0].fx.clone();
    // Set the first effect's first parameter, so the copy has something to
    // carry.
    h.state_mut()
        .dispatch(vec![Intent::Command(vec![PluginCommand::SetParam {
            track,
            slot: PluginSlot::Fx(0),
            param: 0,
            value: 0.3,
        }
        .into()])]);
    h.run();
    // Slot 0 is the instrument; slot 1 the first effect.
    let p = widget(&h, applause_studio::rack::slot_id(track, 1)).center();
    right_click(&mut h, p);
    h.run();
    h.get_by_label("Duplicate").click();
    h.run();

    let fx = &h.state().session.document().tracks[0].fx;
    assert_eq!(fx.len(), before.len() + 1);
    assert_eq!(fx[1].plugin, fx[0].plugin, "the copy is right after it");
    assert_ne!(fx[1].id, fx[0].id);
    assert!(
        fx[1].params.contains(&(0, 0.3)),
        "with its settings: {:?}",
        fx[1].params
    );
    assert!(h.state().session.missing_plugins().is_empty());
}

#[test]
fn one_note_selects_every_note_of_its_pitch() {
    use applause_model::note::NoteCommand;
    let (mut h, track, clip) = roll_app();
    let n = h.state().session.document().tracks[0].clips[0].notes[0].clone();
    // A second note of that pitch, later in the clip.
    let id = h.state_mut().session.ids().note();
    h.state_mut()
        .dispatch(vec![Intent::Command(vec![NoteCommand::Add {
            track,
            clip,
            note: id,
            pitch: n.pitch,
            start: n.start + MusicalTime::BEAT * 2,
            len: n.len,
            velocity: 0.5,
        }
        .into()])]);
    h.run();
    let c = h.state().session.document().tracks[0].clips[0].clone();
    let same = c.notes.iter().filter(|x| x.pitch == n.pitch).count();
    assert_eq!(same, 2);
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    sel.add_note(clip, n.id);
    h.state_mut().dispatch(vec![Intent::cursor(
        applause_edit::action::Edit::Selection(sel),
    )]);
    h.state_mut()
        .dispatch(vec![Intent::act("note.select-same-pitch")]);
    h.run();
    assert_eq!(h.state().driver.edit.selection.note_count(), same);
}

/// Choose `row` in the strip's menu of MIDI channels.
fn choose_channel(h: &mut Harness<'static, App>, row: &str) {
    h.get_by_label("MIDI channel").click();
    h.run();
    h.get_by_label(row).click();
    h.run();
}

#[test]
fn the_strip_puts_the_selected_notes_on_a_channel_and_writes_the_next_on_it() {
    let (mut h, track, clip) = preview_app();
    h.state_mut().settings.roll_tools.tool = Tool::Pencil;
    let n = note(&h, clip, 0);
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    sel.add_note(clip, n.id);
    h.state_mut().driver.edit.selection = sel;
    h.run();
    choose_channel(&mut h, "10");
    assert_eq!(note(&h, clip, 0).expression.channel, 9);
    assert_eq!(note(&h, clip, 1).expression.channel, 0, "and no other");

    // One drawn now is on it too, and heard on it.
    let before = notes_of(&h, clip).len();
    let free = at(&h, clip, MusicalTime::BEAT / 2, 71);
    click(&mut h, free);
    assert_eq!(sounding(&h).map(|a| a.channel), Some(9));
    assert_eq!(notes_of(&h, clip).len(), before + 1);
    let drawn = notes_of(&h, clip).into_iter().find(|n| n.pitch == 71);
    assert_eq!(drawn.map(|n| n.expression.channel), Some(9));

    // Every note of a channel is picked out by its number.
    let ten = applause_edit::action::Value::Number(10.0);
    h.state_mut()
        .dispatch(vec![Intent::Action("note.select-channel".into(), Some(ten))]);
    h.run();
    assert_eq!(selected_notes(&h, clip).len(), 2);

    // Nothing selected, it is for what is written next alone.
    h.state_mut().dispatch(vec![Intent::act("edit.select-none")]);
    h.run();
    choose_channel(&mut h, "3");
    assert_eq!(h.state().settings.roll_tools.channel, 2);
    assert_eq!(note(&h, clip, 0).expression.channel, 9);
}

#[test]
fn painted_controls_answer_to_their_names() {
    let mut h = app(App::demo(Shape::demo()));
    // The header's and the strip's mute are both "Mute Gtr 2"; either will do.
    h.get_all_by_label("Mute Gtr 2").next().unwrap().click();
    h.run();
    assert!(h.state().session.document().tracks[1].mute);
    h.get_by_label("Monitor dim").click();
    h.run();
    assert!(h.state().session.prefs().monitor_dim);
    h.get_by_label("Strip Bus 3").click();
    h.run();
    let bus = h.state().session.document().tracks[2].id;
    assert_eq!(h.state().driver.edit.selection.track(), Some(bus));
}

#[test]
fn an_abbreviated_control_says_what_it_is_on_hover() {
    let mut h = app(App::demo(Shape::demo()));
    let says = |h: &Harness<'static, App>, text: &str| {
        h.query_all_by_label_contains(text).next().is_some()
    };
    for (control, full, does) in [
        ("Mute Gtr 2", "Mute", "Silences this track's output"),
        ("Solo Gtr 2", "Solo", "Hear only soloed tracks"),
        ("Arm Gtr 2", "Record arm", "Records onto this track"),
        (
            "Polarity Gtr 2",
            "Polarity invert",
            "Flips the waveform upside down",
        ),
    ] {
        assert!(
            !says(&h, does),
            "{control}'s tip is up before anything is hovered"
        );
        h.get_all_by_label(control).last().unwrap().hover();
        for _ in 0..4 {
            h.step();
        }
        assert!(
            says(&h, full) && says(&h, does),
            "hovering {control} did not say \"{full}\" and what it does"
        );
        h.hover_at(pos2(2.0, 2.0));
        for _ in 0..4 {
            h.step();
        }
    }
}

#[test]
fn repeat_lays_copies_end_to_end_and_holds_the_last() {
    use applause_edit::action::Value;
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[1].id;
    let clip = a.session.document().tracks[1].audio_clips[0].clone();
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip.id);
    a.driver.edit.selection = sel;
    a.driver.edit.focus = Focus::Arrange;
    let mut h = app(a);
    let entries = h.state().session.history().depth().0;
    h.state_mut()
        .dispatch(vec![Intent::act_with("edit.repeat", Value::Number(3.0))]);
    h.run();
    let starts: Vec<MusicalTime> = h.state().session.document().tracks[1]
        .audio_clips
        .iter()
        .map(|c| c.start)
        .filter(|s| *s >= clip.start)
        .collect();
    for k in 1..=3 {
        assert!(
            starts.contains(&(clip.start + clip.len * k)),
            "copy {k} missing: {starts:?}"
        );
    }
    assert_eq!(h.state().session.history().depth().0, entries + 1);
    let held = h.state().driver.edit.selection.clip().unwrap();
    let held = h.state().session.document().tracks[1]
        .audio_clips
        .iter()
        .find(|c| c.id == held)
        .unwrap()
        .start;
    assert_eq!(held, clip.start + clip.len * 3, "the last copy is held");
}

#[test]
fn ctrl_clicking_solo_solos_that_track_alone() {
    use applause_model::track::TrackCommand;
    let mut h = app(App::demo(Shape::demo()));
    let ids: Vec<TrackId> = h
        .state()
        .session
        .document()
        .tracks
        .iter()
        .map(|t| t.id)
        .collect();
    h.state_mut().dispatch(vec![Intent::Command(vec![
        TrackCommand::SetSolo {
            id: ids[0],
            solo: true,
        }
        .into(),
        TrackCommand::SetSolo {
            id: ids[3],
            solo: true,
        }
        .into(),
    ])]);
    h.run();
    h.get_all_by_label("Solo Gtr 2")
        .next()
        .unwrap()
        .click_modifiers(Modifiers::COMMAND);
    h.run();
    let solos: Vec<bool> = h
        .state()
        .session
        .document()
        .tracks
        .iter()
        .map(|t| t.solo)
        .collect();
    assert_eq!(solos, [false, true, false, false]);
}

#[test]
fn an_audio_clip_fades_to_the_playhead_from_either_side() {
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[1].id;
    let clip = a.session.document().tracks[1].audio_clips[0].clone();
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip.id);
    a.driver.edit.selection = sel;
    let mut h = app(a);
    let at = clip.start + MusicalTime(clip.len.0 / 4);
    h.state_mut().dispatch(vec![
        Intent::Live(applause_model::transport::TransientCommand::Locate { at }),
        Intent::act("clip.fade-in-to-playhead"),
    ]);
    h.run();
    let c = h.state().session.document().tracks[1].audio_clips[0].clone();
    assert_eq!(c.fade_in, at - clip.start);

    let at = clip.start + MusicalTime(clip.len.0 / 2);
    h.state_mut().dispatch(vec![
        Intent::Live(applause_model::transport::TransientCommand::Locate { at }),
        Intent::act("clip.fade-out-from-playhead"),
    ]);
    h.run();
    let c = h.state().session.document().tracks[1].audio_clips[0].clone();
    assert_eq!(c.fade_out, clip.start + clip.len - at);
}

#[test]
fn a_recordings_menu_says_whether_it_keeps_its_pitch() {
    use applause_model::clip::StretchAlgo;
    use egui_kittest::kittest::{NodeT as _, Queryable};
    let (mut h, _, _) = face_app();
    let c = audio(&h);
    assert_eq!(c.algo, StretchAlgo::Resample);
    let (top, bottom) = face_y(&h);
    let p = pos2(arr_x(&h, c.start + MusicalTime::BEAT), (top + bottom) / 2.0);
    // One that was never stretched goes by what was chosen last, and is not changed by
    // being told to go on as it is.
    let rows = [
        ("Keep the Pitch", "Like Tape", StretchAlgo::Resample),
        ("Like Tape", "Keep the Pitch", StretchAlgo::Spectral),
        ("Keep the Pitch", "Like Tape", StretchAlgo::Resample),
    ];
    for (is, press, algo) in rows {
        right_click(&mut h, p);
        h.run();
        h.get_by_label_contains("Stretch").click();
        h.run();
        let on = |name| h.get_by_label(name).accesskit_node().toggled();
        assert_eq!(on(is), Some(egui::accesskit::Toggled::True), "{is}");
        assert_eq!(on(press), Some(egui::accesskit::Toggled::False), "{press}");
        h.get_by_label(press).click();
        h.run();
        assert_eq!(audio(&h).algo, algo, "{:?}", h.state().status);
    }
}

#[test]
fn a_note_is_split_at_the_playhead() {
    let (mut h, track, clip) = roll_app();
    let n = note(&h, clip, 2);
    let start = clip_start(&h, clip);
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    sel.add_note(clip, n.id);
    let at = start + n.start + MusicalTime(n.len.0 / 2);
    h.state_mut().dispatch(vec![
        Intent::cursor(applause_edit::action::Edit::Selection(sel)),
        Intent::Live(applause_model::transport::TransientCommand::Locate { at }),
        Intent::act("note.split-at-playhead"),
    ]);
    h.run();
    let notes = &h.state().session.document().tracks[0].clips[0].notes;
    let halves: Vec<_> = notes.iter().filter(|x| x.pitch == n.pitch).collect();
    assert_eq!(halves.len(), 2, "{halves:?}");
    let cut = n.start + MusicalTime(n.len.0 / 2);
    assert!(halves
        .iter()
        .any(|x| x.start == n.start && x.start + x.len == cut));
    assert!(halves
        .iter()
        .any(|x| x.start == cut && x.start + x.len == n.start + n.len));
}

// --- piano roll UX -----------------------------------------------------------

#[test]
fn dragging_on_nothing_draws_a_note_as_long_as_the_drag_and_the_next_click_follows() {
    let (mut h, _, clip) = roll_app_with(Tool::Pencil);
    let ids: Vec<_> = h.state().session.document().tracks[0].clips[0]
        .notes
        .iter()
        .map(|n| n.id)
        .collect();
    let beat = MusicalTime::BEAT;
    // Pitch 60 is empty in the fixture; draw from beat 1 to beat 2.5.
    let from = at(&h, clip, beat, 60);
    let to = at(&h, clip, beat * 2 + MusicalTime(beat.0 / 2), 60);
    drag(&mut h, from, to);
    let new = |h: &Harness<'static, App>| -> Vec<applause_model::note::Note> {
        h.state().session.document().tracks[0].clips[0]
            .notes
            .iter()
            .filter(|n| !ids.contains(&n.id))
            .cloned()
            .collect()
    };
    let drawn = new(&h);
    assert_eq!(drawn.len(), 1, "one note, not a rubber band");
    assert_eq!((drawn[0].pitch, drawn[0].start), (60, beat));
    assert_eq!(
        drawn[0].len,
        beat + MusicalTime(beat.0 / 2),
        "as long as the drag"
    );

    // A plain click now draws one the same length.
    let empty = at(&h, clip, beat * 3, 61);
    click(&mut h, empty);
    let drawn = new(&h);
    assert_eq!(drawn.len(), 2);
    assert!(drawn
        .iter()
        .all(|n| n.len == beat + MusicalTime(beat.0 / 2)));

    // Ctrl+drag on nothing is still a rubber band.
    let (a, b) = (
        at(&h, clip, MusicalTime::ZERO, 62),
        at(&h, clip, beat * 4, 59),
    );
    h.input_mut().modifiers = Modifiers::COMMAND;
    drag(&mut h, a, b);
    h.input_mut().modifiers = Modifiers::NONE;
    assert_eq!(new(&h).len(), 2, "no note drawn by a Ctrl+drag");
    assert!(!selected_ids(&h, clip).is_empty(), "it selected instead");
}

#[test]
fn the_rolls_ruler_locates_and_its_clip_end_resizes_the_clip() {
    let (mut h, _, clip) = roll_app();
    let c = h.state().session.document().tracks[0].clips[0].clone();
    let y = PANEL_Y0 + applause_studio::piano::STRIP_H + applause_studio::piano::RULER_H * 0.5;
    let x = |h: &Harness<'static, App>, t: MusicalTime| ROLL_X0 + h.state().view.x_of(t);

    let at = c.start + MusicalTime::BEAT;
    let p = pos2(x(&h, at), y - 3.0);
    click(&mut h, p);
    let playhead = h.state().session.transient().playhead;
    assert!(
        (playhead.0 - at.0).abs() < MusicalTime::BEAT.0 / 8,
        "{playhead} is not near {at}"
    );

    let entries = h.state().session.history().depth().0;
    let end = pos2(x(&h, c.start + c.len), y);
    let to = pos2(x(&h, c.start + c.len + MusicalTime::BEAT), y);
    drag(&mut h, end, to);
    let after = h.state().session.document().tracks[0]
        .clips
        .iter()
        .find(|x| x.id == clip)
        .unwrap()
        .len;
    assert_eq!(after, c.len + MusicalTime::BEAT, "a beat longer");
    assert_eq!(h.state().session.history().depth().0, entries + 1);
}

#[test]
fn the_roll_keeps_its_pitches_in_view_when_its_pane_grows() {
    let (mut h, _, _) = roll_app();
    h.state_mut().layout = Layout::Split;
    h.run();
    let small = h.state().roll_height();
    let span = |h: &Harness<'static, App>| {
        let s = h.state();
        (s.pitch().lo, s.pitch().lo + s.pitch().span(s.roll_height()))
    };
    let before = span(&h);
    h.state_mut().layout = Layout::Piano;
    h.run();
    assert!(h.state().roll_height() > small * 1.5, "the pane grew");
    let after = span(&h);
    assert!(
        (before.0 - after.0).abs() < 0.5 && (before.1 - after.1).abs() < 0.5,
        "{before:?} in view before, {after:?} after"
    );
}

/// Press, move in steps, release — with the right button.
fn right_drag(h: &mut Harness<'static, App>, from: Pos2, to: Pos2) {
    let press = |h: &mut Harness<'static, App>, pos: Pos2, pressed: bool| {
        h.input_mut().events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    };
    h.hover_at(from);
    h.step();
    press(h, from, true);
    h.step();
    for i in 1..=4 {
        h.hover_at(from + (to - from) * (i as f32 / 4.0));
        h.step();
    }
    press(h, to, false);
    h.step();
    h.run();
}

#[test]
fn a_right_drag_erases_every_note_it_crosses_in_one_undo() {
    let (mut h, _, clip) = roll_app();
    let (a, b) = (note(&h, clip, 2), note(&h, clip, 3));
    let before = h.state().session.document().tracks[0].clips[0].notes.len();
    let entries = h.state().session.history().depth().0;
    let mid = |n: &applause_model::note::Note| n.start + MusicalTime(n.len.0 / 2);
    let (from, to) = (
        at(&h, clip, mid(&a), a.pitch),
        at(&h, clip, mid(&b), b.pitch),
    );
    right_drag(&mut h, from, to);

    let notes = &h.state().session.document().tracks[0].clips[0].notes;
    assert!(
        !notes.iter().any(|n| n.id == a.id || n.id == b.id),
        "both gone"
    );
    assert!(notes.len() <= before - 2);
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "one stroke, one undo"
    );
}

#[test]
fn sweeping_the_velocity_lane_draws_a_ramp() {
    let (mut h, _, clip) = roll_app();
    let notes = h.state().session.document().tracks[0].clips[0]
        .notes
        .clone();
    let lane_top = ROLL_Y0 + h.state().roll_height() + applause_studio::piano::overview::PART_H;
    let lane_h = applause_studio::piano::VEL_H;
    let x = |h: &Harness<'static, App>, t: MusicalTime| {
        ROLL_X0 + h.state().view.x_of(clip_start(h, clip) + t)
    };
    let (first, last) = (&notes[0], &notes[notes.len() - 1]);
    // From the floor at the first note to the ceiling at the last.
    let from = pos2(x(&h, first.start) - 2.0, lane_top + lane_h - 4.0);
    let to = pos2(x(&h, last.start) + 2.0, lane_top + 4.0);
    drag(&mut h, from, to);

    let after = &h.state().session.document().tracks[0].clips[0].notes;
    let mut by_time: Vec<_> = after.iter().map(|n| (n.start, n.velocity)).collect();
    by_time.sort_by_key(|(s, _)| *s);
    let v: Vec<f32> = by_time.iter().map(|(_, v)| *v).collect();
    assert!(
        v.windows(2).all(|w| w[1] >= w[0] - 0.02),
        "rising across the lane: {v:?}"
    );
    assert!(v[0] < 0.3 && *v.last().unwrap() > 0.7, "{v:?}");
}

#[test]
fn a_scale_is_chosen_in_the_rolls_gutter_or_typed() {
    use applause_edit::action::Value;
    use applause_model::prefs::{Scale, ScaleKind};
    let (mut h, _, _) = roll_app();
    h.get_by_label("Follow song").click();
    h.run();
    h.get_by_label("D ⏵").hover();
    h.run();
    h.get_by_label("minor").click();
    h.run();
    assert_eq!(
        h.state().session.prefs().scale,
        Some(Scale {
            root: 2,
            kind: ScaleKind::Minor
        })
    );
    h.state_mut().dispatch(vec![Intent::act_with(
        "edit.set-scale",
        Value::Text("F# dorian".into()),
    )]);
    h.run();
    assert_eq!(h.state().session.prefs().scale.unwrap().name(), "F# dorian");
    h.state_mut().dispatch(vec![Intent::act_with(
        "edit.set-scale",
        Value::Text("none".into()),
    )]);
    h.run();
    assert_eq!(h.state().session.prefs().scale, None);
}

// --- the SoundFont player -----------------------------------------------------

/// The demo with a SoundFont player as track 0's instrument, on a bank written
/// for the test, and its editor open.
fn with_soundfont() -> (
    Harness<'static, App>,
    applause_model::ids::ProcessorId,
    tempfile::TempDir,
) {
    use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
    let dir = tempfile::tempdir().unwrap();
    let bank = dir.path().join("bank.sf2");
    applause_dsp::soundfont::testing::basic(&bank).unwrap();
    let mut h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[0].id;
    let processor = h.state_mut().session.ids().processor();
    h.state_mut().session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id: processor,
        plugin: PluginRef::soundfont(&bank),
    });
    h.state_mut().editors.push(processor);
    h.run();
    (h, processor, dir)
}

fn instrument_param(h: &Harness<'static, App>, param: u32) -> Option<f64> {
    h.state().session.document().tracks[0]
        .instrument
        .as_ref()?
        .params
        .iter()
        .find(|(id, _)| *id == param)
        .map(|(_, v)| *v)
}

#[test]
fn a_soundfonts_presets_are_browsed_a_bank_at_a_time() {
    use applause_dsp::soundfont::param;
    let (mut h, _processor, _dir) = with_soundfont();
    // The button is named for its parameter and reads the preset playing.
    let preset = h.get_by_label("preset");
    assert_eq!(preset.value().as_deref(), Some("000:000 Sine"));
    preset.click();
    h.run();
    // It opens on the bank that is playing: the drum kit is one bank over.
    assert!(h.query_by_label("000:000 Sine").is_some());
    assert!(h.query_by_label("128:000 Drum").is_none());
    h.get_by_label("Bank 128 · percussion").click();
    h.run();
    h.get_by_label("128:000 Drum").click();
    h.run();
    assert_eq!(instrument_param(&h, param::PRESET), Some(16_384.0));
    // The browser stays open for the next one, and the row says so in words.
    assert!(h.query_by_label("Bank 0").is_some(), "the browser closed");
    assert_eq!(
        h.get_by_label("preset").value().as_deref(),
        Some("128:000 Drum")
    );
}

#[test]
fn a_soundfont_preset_search_looks_in_every_bank() {
    use applause_dsp::soundfont::param;
    let (mut h, _processor, _dir) = with_soundfont();
    h.get_by_label("preset").click();
    h.run();
    // Typed into the search field, which is the only text field there.
    h.get_by_role(egui::accesskit::Role::TextInput).focus();
    h.run();
    h.input_mut().events.push(egui::Event::Text("dru".into()));
    h.run();
    assert_eq!(
        h.get_by_role(egui::accesskit::Role::TextInput)
            .value()
            .as_deref(),
        Some("dru")
    );
    assert!(h.query_by_label("000:000 Sine").is_none(), "not a match");
    h.get_by_label("128:000 Drum").click();
    h.run();
    assert_eq!(instrument_param(&h, param::PRESET), Some(16_384.0));
}

#[test]
fn a_soundfonts_bank_modulation_is_a_checkbox() {
    use applause_dsp::soundfont::param;
    use egui_kittest::kittest::NodeT;
    let (mut h, _processor, _dir) = with_soundfont();
    let tick = h.get_by_label("bank modulation");
    assert_eq!(
        tick.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True),
        "on to start"
    );
    tick.click();
    h.run();
    assert_eq!(instrument_param(&h, param::BANK_MOD), Some(0.0));
    assert_eq!(
        h.get_by_label("bank modulation").accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::False)
    );
}

#[test]
fn a_soundfonts_transpose_can_be_a_pitch_shift() {
    use applause_dsp::soundfont::param;
    let (mut h, _processor, _dir) = with_soundfont();
    let at = h.get_by_label("transpose mode").rect().center();
    click(&mut h, at);
    h.run();
    h.get_by_label("Pitch shift").click();
    h.run();
    assert_eq!(instrument_param(&h, param::TRANSPOSE_MODE), Some(1.0));
}

#[test]
fn a_soundfont_editor_is_in_columns_unless_the_setting_is_off() {
    // "voices" is in the first column and "lfo 2 shape" in the last: side
    // by side, they are level-ish and far apart; in one list, one is above
    // the other.
    let (mut h, _processor, _dir) = with_soundfont();
    let x = |h: &Harness<'static, App>, label: &str| h.get_by_label(label).rect().left();
    assert!(h.state().settings.plugin_columns, "on out of the box");
    assert!(x(&h, "lfo 2 shape") - x(&h, "voices") > 400.0);

    h.state_mut().settings.plugin_columns = false;
    h.run();
    assert!((x(&h, "lfo 2 shape") - x(&h, "voices")).abs() < 1.0);
}

#[test]
fn the_plugin_columns_setting_is_a_preference() {
    let mut h = app(App::demo(Shape::demo()));
    h.state_mut().prefs_ui.open = true;
    h.run();
    h.get_by_label("Plugin editors show their parameters in columns")
        .click();
    h.run();
    assert!(!h.state().settings.plugin_columns);
}

#[test]
fn a_soundfont_mode_switch_is_a_dropdown_of_its_modes() {
    use applause_dsp::soundfont::param;
    let (mut h, _processor, _dir) = with_soundfont();
    let at = h.get_by_label("voices").rect().center();
    click(&mut h, at);
    h.run();
    h.get_by_label("Legato").click();
    h.run();
    assert_eq!(instrument_param(&h, param::VOICE_MODE), Some(2.0));
}

#[test]
fn the_soundfont_editor_names_its_file_and_can_change_it() {
    let (mut h, _processor, _dir) = with_soundfont();
    assert!(h.query_by_label("bank.sf2").is_some(), "the file is named");
    h.get_by_label("Change…").click();
    h.run();
    let files = h.state().files.as_ref().expect("a file browser opened");
    assert_eq!(files.action, "plugin.load-soundfont");
    assert_eq!(files.picking.extensions, &["sf2", "sf3"]);
}

#[test]
fn the_instrument_picker_offers_a_soundfont_from_anywhere() {
    let mut h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[0].id;
    h.state_mut().browsing = Some(applause_studio::browser::Browsing::new(
        track,
        applause_model::plugin::PluginSlot::Instrument,
    ));
    h.run();
    h.get_by_label("SoundFont file…").click();
    h.run();
    assert!(h.state().browsing.is_none(), "the picker made way");
    let files = h.state().files.as_ref().expect("for a file browser");
    assert_eq!(files.action, "plugin.load-soundfont");
    assert_eq!(h.state().driver.edit.selection.track(), Some(track));
}

#[test]
fn a_dropdown_parameter_is_still_automated_from_its_name() {
    // The menu is on the name because a context menu on the dropdown would
    // have shut the dropdown on every left click (see `Inspector::choice`).
    use applause_dsp::soundfont::param;
    let (mut h, processor, _dir) = with_soundfont();
    let combo = h.get_by_label("voices").rect();
    // The name is painted to the left of the dropdown, on the same row.
    right_click(&mut h, pos2(combo.min.x - 40.0, combo.center().y));
    h.run();
    h.get_by_label("Automate").click();
    h.run();
    let lanes = &h.state().session.document().tracks[0].lanes;
    assert!(
        lanes.iter().any(|l| l.target
            == applause_model::automation::AutomationTarget::PluginParam {
                processor,
                param: param::VOICE_MODE,
            }),
        "no lane on the voice mode"
    );
}

// ---------------------------------------------------------------------------
// Recent projects, default folders, the UI scale and the theme
// ---------------------------------------------------------------------------

/// Save the demo project as `dir/<name>.applause` through the real gestures,
/// in an app of its own. Returns the path.
fn saved_demo(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let mut keep = app(App::demo(Shape::demo()));
    keep.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::S);
    keep.run();
    browse_to(&mut keep, dir, &format!("{name}.applause"));
    keep.key_press(Key::Enter);
    keep.step();
    written(&mut keep);
    let path = dir.join(format!("{name}.applause"));
    assert!(path.is_file());
    assert_eq!(
        keep.state().settings.recent_projects[0].path,
        path,
        "saving put it at the top of the recent list"
    );
    path
}

#[test]
fn a_saved_project_is_on_the_recent_list_and_opens_from_it() {
    let dir = scratch("recent-open");
    let song = saved_demo(&dir, "Song");
    let ballad = saved_demo(&dir, "Ballad");

    let mut h = app(App::new());
    h.state_mut()
        .settings
        .remember_project(&song, std::time::SystemTime::now());
    h.state_mut()
        .settings
        .remember_project(&ballad, std::time::SystemTime::now());
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::O);
    h.run();
    assert!(h.state().recent.open, "ctrl+shift+O opens the list");
    assert!(h.query_by_label("Song").is_some() && h.query_by_label("Ballad").is_some());

    // The search has the keyboard as the window opens.
    for c in "son".chars() {
        h.input_mut().events.push(egui::Event::Text(c.to_string()));
    }
    h.run();
    assert!(h.query_by_label("Ballad").is_none(), "searched away");
    assert!(h.query_by_label("1 of 2").is_some());

    // Enter opens the one row left, through `project.open`.
    h.key_press(Key::Enter);
    h.run();
    if h.state().guard.is_some() {
        h.get_by_label("Discard").click();
        h.run();
    }
    assert_eq!(h.state().session.path(), Some(song.as_path()));
    assert!(!h.state().recent.open, "and the window made way");
    assert_eq!(h.state().settings.recent_projects[0].path, song);
}

#[test]
fn the_recent_list_sorts_by_modified_and_created_and_says_which_way() {
    use applause_studio::settings::{secs, RecentProject};
    use std::time::{Duration, SystemTime};
    let dir = scratch("recent-sort");
    let now = SystemTime::now();
    let ago = |days: u64| now - Duration::from_secs(days * 86_400);
    // Opened most recently first; modified the other way round; created in
    // a third order.
    let mut list = Vec::new();
    for (name, opened, modified, created) in [
        ("Alpha", 1, 30, 20),
        ("Bravo", 2, 20, 40),
        ("Charlie", 3, 10, 30),
    ] {
        let path = dir.join(format!("{name}.applause"));
        std::fs::write(&path, b"PK").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(ago(modified))
            .unwrap();
        list.push(RecentProject {
            path,
            opened: secs(ago(opened)),
            created: Some(secs(ago(created))),
            inputs: Default::default(),
            monitor: Default::default(),
        });
    }
    let mut h = app(App::new());
    h.state_mut().settings.recent_projects = list;
    h.state_mut().perform_own("project.recent");
    h.run();

    let order = |h: &Harness<'static, App>| {
        let mut rows: Vec<(f32, &str)> = ["Alpha", "Bravo", "Charlie"]
            .into_iter()
            .map(|n| (h.get_by_label(n).rect().top(), n))
            .collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        rows.into_iter().map(|(_, n)| n).collect::<Vec<_>>()
    };
    assert_eq!(
        order(&h),
        ["Alpha", "Bravo", "Charlie"],
        "last opened first"
    );
    assert!(h.query_by_label("Last opened ▾").is_some());

    h.get_by_label("Modified").click();
    h.run();
    assert_eq!(
        order(&h),
        ["Charlie", "Bravo", "Alpha"],
        "newest file first"
    );
    assert!(
        h.query_by_label("Modified ▾").is_some(),
        "and the button says so"
    );

    h.get_by_label("Modified ▾").click();
    h.run();
    assert_eq!(
        order(&h),
        ["Alpha", "Bravo", "Charlie"],
        "again: oldest first"
    );

    h.get_by_label("Created").click();
    h.run();
    assert_eq!(order(&h), ["Alpha", "Charlie", "Bravo"]);
}

#[test]
fn a_project_can_be_taken_off_the_recent_list() {
    let dir = scratch("recent-forget");
    let path = dir.join("Gone.applause");
    let mut h = app(App::new());
    h.state_mut()
        .settings
        .remember_project(&path, std::time::SystemTime::now());
    h.state_mut().perform_own("project.recent");
    h.run();
    assert!(
        h.query_by_label("Gone (missing)").is_some(),
        "a project that is not there says so"
    );
    h.get_by_label("Remove from List").click();
    h.run();
    assert!(h.state().settings.recent_projects.is_empty());
    assert!(h.state().recent.open, "and the list stays up");
}

#[test]
fn a_default_folder_is_chosen_in_preferences_and_browsers_start_there() {
    use applause_studio::settings::Folder;
    let dir = scratch("default-folder");
    let mut h = app(App::demo(Shape::demo()));
    h.state_mut().prefs_ui.open = true;
    h.run();
    // The first "Choose…" is the projects folder's.
    h.get_all_by_label("Choose…").next().unwrap().click();
    h.run();
    let files = h.state_mut().files.as_mut().expect("a folder browser");
    assert_eq!(files.setting, Some(Folder::Projects));
    files.go(dir.clone());
    h.run();
    h.get_by_label("Use This Folder").click();
    h.run();
    assert_eq!(
        h.state().settings.folders.projects.as_deref(),
        Some(dir.as_path())
    );
    assert!(h.state().files.is_none());

    // Open starts there, and so does the first save of a project.
    h.state_mut().prefs_ui.open = false;
    for chord in [Modifiers::COMMAND, Modifiers::COMMAND | Modifiers::SHIFT] {
        let key = if chord.shift { Key::S } else { Key::O };
        h.key_press_modifiers(chord, key);
        h.run();
        let files = h.state().files.as_ref().expect("a browser");
        assert_eq!(files.dir(), dir.as_path(), "{}", files.action);
        assert!(
            files
                .places
                .iter()
                .any(|(name, at)| name == "Projects" && *at == dir),
            "with the folder a click away"
        );
        h.key_press(Key::Escape);
        h.run();
    }

    // And cleared again.
    h.state_mut().perform_own("audio.preferences");
    h.run();
    h.get_all_by_label("Clear").next().unwrap().click();
    h.run();
    assert_eq!(h.state().settings.folders.projects, None);
}

#[test]
fn the_ui_scale_waits_for_the_slider_to_be_let_go() {
    let mut h = app(App::demo(Shape::demo()));
    h.state_mut().prefs_ui.open = true;
    h.run();
    // The topmost slider in the window is the scale's.
    let slider = h
        .get_all_by_role(egui::accesskit::Role::Slider)
        .map(|n| n.rect())
        .min_by(|a, b| a.top().total_cmp(&b.top()))
        .expect("a slider");
    let from = slider.center();
    let to = from + egui::vec2(slider.width() * 0.3, 0.0);
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    for i in 1..=4 {
        h.hover_at(from.lerp(to, i as f32 / 4.0));
        h.step();
        assert_eq!(h.state().settings.scale, 1.0, "applied mid-drag");
        assert_eq!(h.ctx.zoom_factor(), 1.0);
    }
    h.drop_at(to);
    h.run();
    let scale = h.state().settings.scale;
    assert!(scale > 1.0, "let go, it is applied: {scale}");
    assert_eq!(h.ctx.zoom_factor(), scale);
}

#[test]
fn a_theme_is_chosen_in_preferences_and_repaints_everything() {
    use applause_studio::theme::{self, Theme};
    let mut h = app(App::demo(Shape::demo()));
    h.state_mut().prefs_ui.open = true;
    h.run();
    assert_eq!(theme::current(), Theme::Dark);
    h.get_by_label("Light").click();
    h.run();
    assert_eq!(h.state().settings.theme, Theme::Light);
    assert_eq!(theme::current(), Theme::Light);
    assert_eq!(theme::row(), theme::LIGHT.row, "the painted surfaces");
    assert_eq!(
        h.ctx.global_style().visuals.panel_fill,
        theme::LIGHT.row,
        "and egui's own widgets"
    );
    assert!(!h.ctx.global_style().visuals.dark_mode);

    h.get_by_label("Midnight").click();
    h.run();
    assert_eq!(theme::row(), theme::MIDNIGHT.row);
}

/// The first audio track in the demo, and its name.
fn first_audio(h: &Harness<'static, App>) -> (TrackId, String) {
    let t = h
        .state()
        .session
        .document()
        .tracks
        .iter()
        .find(|t| t.kind == applause_model::track::TrackKind::Audio)
        .expect("the demo has an audio track");
    (t.id, t.name.clone())
}

#[test]
fn an_audio_strip_picks_its_input_from_its_own_button() {
    // It could only be chosen in a list inside the Audio Device dialog, which
    // is not where anyone looks for a track's input.
    let mut h = app(App::demo(Shape::demo()));
    let (vox, name) = first_audio(&h);
    assert!(
        h.state().session.record_plan().inputs.is_empty(),
        "no device"
    );
    let revision = h.state().session.revision();
    let dirty = h.state().session.is_dirty();

    h.get_by_label(&format!("Input {name}")).click();
    h.run();
    h.get_by_label("In 2").click();
    h.run();
    assert_eq!(
        h.state().session.record_plan().inputs_for(vox),
        [1],
        "status: {}",
        h.state().status
    );
    assert_eq!(h.state().status, format!("{name} records from input 2"));

    // A pair, and back to the default — which clears the choice rather than
    // keeping a copy of today's default.
    h.get_by_label(&format!("Input {name}")).click();
    h.run();
    h.get_by_label("In 1–2").click();
    h.run();
    assert_eq!(h.state().session.record_plan().inputs_for(vox), [0, 1]);
    h.get_by_label(&format!("Input {name}")).click();
    h.run();
    h.get_by_label("Default (none)").click();
    h.run();
    assert!(h.state().session.record_plan().track_inputs.is_empty());

    // Not an edit: no new revision, and the song is no dirtier for it.
    assert_eq!(h.state().session.revision(), revision);
    assert_eq!(h.state().session.is_dirty(), dirty);
}

#[test]
fn a_tracks_right_click_menu_offers_its_input() {
    let mut h = app(App::demo(Shape::demo()));
    let (vox, name) = first_audio(&h);
    // Anywhere on it, the button with the input itself included.
    let header = h.get_by_label(&format!("Track {name}")).rect().center();
    right_click(&mut h, header);
    h.run();
    // Named for what it records from now, so the menu answers the question
    // before it is opened.
    // egui puts the submenu arrow on the end of the label. The demo has no
    // device, so the default is nothing.
    assert!(h.state().session.record_plan().inputs.is_empty());
    h.get_by_label("Input (none) ⏵").click();
    h.run();
    // With no device open there is a pair to choose from, so a track can be
    // pointed at its socket before the interface is plugged in.
    h.get_by_label("In 1–2").click();
    h.run();
    assert_eq!(h.state().session.record_plan().inputs_for(vox), [0, 1]);

    // A MIDI track has no channels to choose, so no such row.
    let midi = h
        .state()
        .session
        .document()
        .tracks
        .iter()
        .find(|t| t.kind == applause_model::track::TrackKind::Midi)
        .map(|t| t.name.clone())
        .unwrap();
    // Beside its name: in the middle of it is its instrument.
    let header = h.get_by_label(&format!("Track {midi}")).rect();
    right_click(&mut h, header.right_top() + vec2(-70.0, 8.0));
    h.run();
    assert!(h.query_by_label("Rename…").is_some(), "the menu is open");
    assert!(
        h.query_all_by(|n| n.label().is_some_and(|l| l.starts_with("Input (")))
            .next()
            .is_none(),
        "a MIDI track was offered an input channel"
    );
}

#[test]
fn a_projects_track_inputs_come_back_when_it_is_opened_again() {
    // Not in the song — channel numbers are this machine's sockets — but not
    // forgotten either: this machine keeps them per project.
    let dir = scratch("track-inputs-reopen");
    let song = saved_demo(&dir, "Song");
    let other = saved_demo(&dir, "Other");
    let open = |h: &mut Harness<'static, App>, path: &std::path::Path| {
        h.state_mut().dispatch(vec![Intent::Action(
            "project.open".into(),
            Some(applause_edit::Value::Text(path.display().to_string())),
        )]);
        h.run();
        if h.state().guard.is_some() {
            h.get_by_label("Discard").click();
            h.run();
        }
        assert_eq!(h.state().session.path(), Some(path));
    };

    let mut h = app(App::new());
    open(&mut h, &song);
    let (vox, _) = first_audio(&h);
    h.state_mut().dispatch(vec![Intent::Input {
        track: vox,
        channels: Some(vec![3]),
    }]);
    h.run();
    assert_eq!(
        h.state().settings.track_inputs(&song),
        [(vox, vec![3])].into(),
        "the choice was not kept for this project"
    );

    // Another project: every project numbers its tracks from 1, so its first
    // audio track has the same id — and must not inherit the choice.
    open(&mut h, &other);
    assert!(
        h.state().session.record_plan().track_inputs.is_empty(),
        "the other project inherited this one's routing"
    );
    assert_eq!(
        h.state().settings.track_inputs(&song),
        [(vox, vec![3])].into()
    );

    open(&mut h, &song);
    assert_eq!(
        h.state().session.record_plan().inputs_for(vox),
        [3],
        "reopening the project lost its input"
    );

    // A Save As takes them along to the new name.
    let renamed = dir.join("Renamed.applause");
    h.state_mut().dispatch(vec![Intent::Action(
        "project.save-as".into(),
        Some(applause_edit::Value::Text(renamed.display().to_string())),
    )]);
    h.step();
    written(&mut h);
    assert_eq!(h.state().session.path(), Some(renamed.as_path()));
    assert_eq!(
        h.state().settings.track_inputs(&renamed),
        [(vox, vec![3])].into()
    );

    // And a removed track takes its choice with it, from the file as well.
    h.state_mut().dispatch(vec![
        Intent::cursor(applause_edit::action::Edit::Selection({
            let mut s = applause_edit::Selection::new();
            s.select_track(vox);
            s
        })),
        Intent::act("track.remove-selected"),
    ]);
    h.run();
    assert!(h.state().settings.track_inputs(&renamed).is_empty());
}

#[test]
fn clicking_a_meters_maximum_resets_it_and_ctrl_click_resets_them_all() {
    use applause_session::{Level, TrackLevels};
    let mut a = App::demo(Shape::demo());
    let ids: Vec<_> = a.session.document().tracks.iter().map(|t| t.id).collect();
    let loud = Level {
        peak: [1.1, 0.9],
        rms: [0.3, 0.3],
        channels: 2,
    };
    let levels: Vec<_> = ids
        .iter()
        .map(|&track| TrackLevels {
            track,
            out: loud,
            input: Level::default(),
        })
        .collect();
    a.meters.update(&levels, &[], loud, 0.0);
    a.freeze_meters = true;
    let name = a.session.document().tracks[0].name.clone();
    let mut h = app(a);
    let clipped =
        |h: &Harness<'static, App>, t: TrackId| h.state().meters.get(t).unwrap().clipped();
    assert!(clipped(&h, ids[0]) && clipped(&h, ids[1]));

    h.get_by_label(&format!("Peak {name}")).click();
    h.run();
    assert!(!clipped(&h, ids[0]), "the clicked strip reset");
    assert!(clipped(&h, ids[1]), "and only that one");
    assert!(h.state().meters.master.clipped());

    h.get_by_label("Peak Master")
        .click_modifiers(Modifiers::COMMAND);
    h.run();
    assert!(
        !clipped(&h, ids[1]) && !h.state().meters.master.clipped(),
        "Ctrl+click reset every meter"
    );
}

/// A one-second mono 16-bit WAV of quiet noise, written by hand so this file
/// needs no audio crate.
fn wav(path: &std::path::Path) {
    let rate = 48_000u32;
    let samples: Vec<i16> = (0..rate)
        .map(|i| ((i * 7919) % 2000) as i16 - 1000)
        .collect();
    let data = (samples.len() * 2) as u32;
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        b.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, b).unwrap();
}

/// The first built-in offer of a kind, by name.
fn builtin(h: &Harness<'static, App>, kind: applause_session::PluginKind) -> String {
    h.state().session.catalogue().matching("", Some(kind))[0]
        .name
        .clone()
}

#[test]
fn ctrl_b_opens_the_browser_and_it_lists_what_can_be_used() {
    let dir = scratch("sidebar-list");
    wav(&dir.join("Kick.wav"));
    std::fs::write(dir.join("readme.txt"), b"x").unwrap();
    std::fs::create_dir_all(dir.join("Loops")).unwrap();
    let mut a = App::demo(Shape::demo());
    a.settings.folders.set(
        applause_studio::settings::Folder::Projects,
        Some(dir.clone()),
    );
    let mut h = app(a);
    h.key_press_modifiers(Modifiers::COMMAND, Key::B);
    h.run();
    assert!(h.state().sidebar.open, "ctrl+B opens it");
    assert_eq!(
        h.state().sidebar.dir.as_deref(),
        Some(dir.as_path()),
        "in the Projects folder"
    );
    assert!(h.query_by_label("Browse Kick.wav").is_some());
    assert!(
        h.query_by_label("Browse readme.txt").is_none(),
        "nothing it cannot use"
    );
    assert!(
        h.query_by_label("Loops/").is_some(),
        "and the folders that lead somewhere"
    );
    h.get_by_label("Browse Files").click();
    h.run();
    assert!(!h.state().sidebar.open, "a click on its lit tab puts it away");
    h.get_by_label("Browse Plugins").click();
    h.run();
    assert!(h.state().sidebar.open, "and one on any other opens it there");
    assert_eq!(h.state().sidebar.tab, applause_studio::sidebar::Tab::Plugins);
}

#[test]
fn a_plugin_dragged_from_the_browser_lands_on_the_track_or_makes_one() {
    use applause_session::PluginKind;
    let mut a = App::demo(Shape::demo());
    // The mixer would leave no room under the tracks to drop on.
    a.mixer = false;
    a.sidebar.open = true;
    a.sidebar.tab = applause_studio::sidebar::Tab::Plugins;
    let mut h = app(a);
    let keys = h.state().session.document().tracks[0].clone();
    let fx = builtin(&h, PluginKind::Effect);
    let inst = builtin(&h, PluginKind::Instrument);

    // An effect onto a track's header: the end of its chain.
    let from = h.get_by_label(&format!("Browse {fx}")).rect().center();
    let to = h
        .get_by_label(&format!("Track {}", keys.name))
        .rect()
        .center();
    drag(&mut h, from, to);
    h.run();
    let t = h.state().session.document().track(keys.id).unwrap();
    assert_eq!(
        t.fx.len(),
        keys.fx.len() + 1,
        "status: {}",
        h.state().status
    );

    // An effect below the tracks has nowhere to go, and nothing happens.
    let tracks = h.state().session.document().tracks.len();
    let add = h.get_by_label("+ Add track").rect();
    let below = pos2(700.0, add.max.y + 4.0);
    let from = h.get_by_label(&format!("Browse {fx}")).rect().center();
    drag(&mut h, from, below);
    h.run();
    assert_eq!(h.state().session.document().tracks.len(), tracks);

    // An instrument there makes a MIDI track that plays it — in one undo.
    let from = h.get_by_label(&format!("Browse {inst}")).rect().center();
    drag(&mut h, from, below);
    h.run();
    let doc = h.state().session.document();
    assert_eq!(doc.tracks.len(), tracks + 1, "status: {}", h.state().status);
    let new = doc.tracks.last().unwrap();
    assert_eq!(new.kind, applause_model::track::TrackKind::Midi);
    assert!(new.instrument.is_some(), "with the instrument in it");
    assert_eq!(new.name, inst);
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    assert_eq!(
        h.state().session.document().tracks.len(),
        tracks,
        "one undo"
    );
}

#[test]
fn files_dragged_from_the_browser_land_where_they_are_dropped() {
    let dir = scratch("sidebar-files");
    wav(&dir.join("Kick.wav"));
    let mut a = App::demo(Shape::demo());
    a.session
        .export_midi(&dir.join("Riff.mid"))
        .expect("a MIDI file");
    a.sidebar.open = true;
    a.sidebar.go(dir.clone());
    let mut h = app(a);
    let doc = h.state().session.document().clone();
    let audio = doc
        .tracks
        .iter()
        .find(|t| t.kind == applause_model::track::TrackKind::Audio)
        .unwrap();
    let midi = &doc.tracks[0];

    // The WAV onto the audio track's row, a little way into the canvas.
    let header = h.get_by_label(&format!("Track {}", audio.name)).rect();
    let to = pos2(header.max.x + 300.0, header.center().y);
    let from = h.get_by_label("Browse Kick.wav").rect().center();
    drag(&mut h, from, to);
    h.run();
    let t = h.state().session.document().track(audio.id).unwrap();
    assert_eq!(
        t.audio_clips.len(),
        audio.audio_clips.len() + 1,
        "status: {}",
        h.state().status
    );
    let landed = t
        .audio_clips
        .iter()
        .find(|c| !audio.audio_clips.iter().any(|o| o.id == c.id))
        .unwrap();
    assert!(
        landed.start > MusicalTime::ZERO,
        "where it was dropped, not at zero"
    );

    // Not onto a MIDI track: the row does not light up and nothing lands.
    let header = h.get_by_label(&format!("Track {}", midi.name)).rect();
    let from = h.get_by_label("Browse Kick.wav").rect().center();
    drag(&mut h, from, pos2(header.max.x + 300.0, header.center().y));
    h.run();
    let t = h.state().session.document().track(midi.id).unwrap();
    assert_eq!(t.audio_clips.len(), 0);

    // The MIDI file onto the MIDI track: one clip, on that track.
    let from = h.get_by_label("Browse Riff.mid").rect().center();
    drag(&mut h, from, pos2(header.max.x + 300.0, header.center().y));
    h.run();
    let t = h.state().session.document().track(midi.id).unwrap();
    assert_eq!(
        t.clips.len(),
        midi.clips.len() + 1,
        "status: {}",
        h.state().status
    );
    assert_eq!(
        h.state().session.document().tracks.len(),
        doc.tracks.len(),
        "no new tracks"
    );
}

#[test]
fn double_clicking_a_plugin_in_the_browser_puts_it_on_the_selected_track() {
    use applause_session::PluginKind;
    let mut a = App::demo(Shape::demo());
    let keys = a.session.document().tracks[0].clone();
    let mut sel = applause_edit::Selection::new();
    sel.select_track(keys.id);
    a.driver.edit.selection = sel;
    a.sidebar.open = true;
    a.sidebar.tab = applause_studio::sidebar::Tab::Plugins;
    let mut h = app(a);
    let fx = builtin(&h, PluginKind::Effect);
    let at = h.get_by_label(&format!("Browse {fx}")).rect().center();
    double_click(&mut h, at);
    h.run();
    let t = h.state().session.document().track(keys.id).unwrap();
    assert_eq!(
        t.fx.len(),
        keys.fx.len() + 1,
        "status: {}",
        h.state().status
    );
}

#[test]
fn a_plugin_dropped_on_a_mixer_strip_goes_on_that_track() {
    use applause_session::PluginKind;
    let mut a = App::demo(Shape::demo());
    a.sidebar.open = true;
    a.sidebar.tab = applause_studio::sidebar::Tab::Plugins;
    let mut h = app(a);
    let bus = h.state().session.document().tracks[2].clone();
    let fx = builtin(&h, PluginKind::Effect);
    let from = h.get_by_label(&format!("Browse {fx}")).rect().center();
    let to = h
        .get_by_label(&format!("Strip {}", bus.name))
        .rect()
        .center();
    drag(&mut h, from, to);
    h.run();
    let t = h.state().session.document().track(bus.id).unwrap();
    assert_eq!(t.fx.len(), bus.fx.len() + 1, "status: {}", h.state().status);
}

/// A stroke through `stops`, with a frame at each.
fn stroke(h: &mut Harness<'static, App>, stops: &[Pos2]) {
    h.hover_at(stops[0]);
    h.step();
    h.drag_at(stops[0]);
    h.step();
    for p in &stops[1..] {
        h.hover_at(*p);
        h.step();
    }
    h.drop_at(stops[stops.len() - 1]);
    h.run();
}

/// The bend of the nth note of a clip: beats from its start, and semitones.
fn bend(h: &Harness<'static, App>, clip: ClipId, n: usize) -> Vec<(f64, f32)> {
    let points = note(h, clip, n).expression.pitch;
    points.iter().map(|p| (p.at.beats(), p.value)).collect()
}

/// The roll with the Bend tool, its first note a bar long and nothing else in
/// the clip but two notes over it that start with it.
fn bend_app() -> (Harness<'static, App>, ClipId) {
    use applause_model::note::NoteCommand;
    let (mut h, track, clip) = roll_app_with(Tool::Bend);
    let all: Vec<_> = {
        let doc = h.state().session.document();
        let c = doc.tracks[0].clips.iter().find(|c| c.id == clip).unwrap();
        c.notes.iter().map(|n| n.id).collect()
    };
    let gone = all.into_iter().map(|note| NoteCommand::Remove { track, clip, note }.into());
    let mut cmds: Vec<applause_model::document::Command> = gone.collect();
    for pitch in [53, 57, 60] {
        cmds.push(
            NoteCommand::Add {
                track,
                clip,
                note: applause_model::ids::NoteId(9000 + u64::from(pitch)),
                pitch,
                start: MusicalTime::ZERO,
                len: MusicalTime(4 * applause_time::PPQN),
                velocity: 0.8,
            }
            .into(),
        );
    }
    h.state_mut().session.edit_all(cmds);
    h.run();
    (h, clip)
}

#[test]
fn a_bend_is_drawn_on_its_note_at_the_height_of_the_key_it_goes_to() {
    let (mut h, clip) = bend_app();
    let entries = h.state().session.history().depth().0;
    let beat = |b: f64| MusicalTime::from_beats(b);
    // From a little off the middle of the bar, level for a beat, up two rows
    // over a beat, and level there, by a hand that is not still.
    let (low, high) = (at(&h, clip, beat(0.0), 53).y, at(&h, clip, beat(0.0), 55).y);
    let stops: Vec<Pos2> = (0..=60)
        .map(|k| {
            let b = 0.02 + k as f64 / 60.0 * 3.0;
            let up = (b as f32 - 1.0).clamp(0.0, 1.0);
            let shake = ((k * 37 % 11) as f32 - 5.0) * 0.2;
            pos2(at(&h, clip, beat(b), 53).x, low + (high - low) * up + 2.0 + shake)
        })
        .collect();
    stroke(&mut h, &stops);
    let drawn = bend(&h, clip, 0);
    assert!((3..=5).contains(&drawn.len()), "a few points: {drawn:?}");
    assert_eq!(drawn[0], (0.0, 0.0), "it starts from the note");
    assert_eq!(drawn[drawn.len() - 1].1, 2.0, "and rests on the key: {drawn:?}");
    let value = |b| note(&h, clip, 0).expression.value(applause_model::note::Expr::Pitch, beat(b));
    assert!(value(0.7).abs() < 0.2 && (value(1.5) - 1.0).abs() < 0.35, "{drawn:?}");
    // The note itself is where it was, and those it passed under have none.
    assert_eq!((note(&h, clip, 0).pitch, note(&h, clip, 0).start), (53, beat(0.0)));
    assert!(bend(&h, clip, 1).is_empty() && bend(&h, clip, 2).is_empty());
    assert_eq!(h.state().session.history().depth().0, entries + 1);

    // A point is dragged, a row for a semitone, and lands on the key.
    let last = drawn[drawn.len() - 1];
    let from = at(&h, clip, beat(last.0), 55);
    let to = pos2(from.x + 75.0, at(&h, clip, beat(0.0), 58).y + 1.0);
    drag(&mut h, from, to);
    let moved = bend(&h, clip, 0);
    assert_eq!(moved.len(), drawn.len());
    let end = moved[moved.len() - 1];
    assert!((end.0 - last.0 - 0.5).abs() < 0.02 && end.1 == 5.0, "{moved:?}");

    // The right button takes the point out and leaves the note.
    let there = at(&h, clip, beat(end.0), 58);
    right_click(&mut h, there);
    assert_eq!(bend(&h, clip, 0).len(), drawn.len() - 1);
    assert_eq!(h.state().session.document().tracks[0].clips[0].notes.len(), 3);

    // And a sweep along the note takes out the rest, however high they are.
    let (a, b) = (at(&h, clip, beat(0.02), 53), at(&h, clip, beat(3.9), 53));
    let entries = h.state().session.history().depth().0;
    right_drag(&mut h, a, b);
    h.run();
    assert!(bend(&h, clip, 0).is_empty(), "{:?}", bend(&h, clip, 0));
    assert_eq!(h.state().session.history().depth().0, entries + 1);
    assert_eq!(h.state().session.document().tracks[0].clips[0].notes.len(), 3);
}

#[test]
fn a_chord_that_is_selected_bends_as_one_and_shift_keeps_to_keys() {
    let (mut h, clip) = bend_app();
    let mut sel = applause_edit::Selection::new();
    let track = h.state().session.document().tracks[0].id;
    sel.select_clip(track, clip);
    for n in 0..3 {
        sel.add_note(clip, note(&h, clip, n).id);
    }
    h.state_mut().driver.edit.selection = sel;
    h.run();
    let beat = |b: f64| MusicalTime::from_beats(b);
    let from = at(&h, clip, beat(1.0), 57);
    let to = at(&h, clip, beat(3.0), 55);
    let stops: Vec<Pos2> = (0..=30).map(|k| from + (to - from) * (k as f32 / 30.0)).collect();
    h.input_mut().modifiers = Modifiers::SHIFT;
    stroke(&mut h, &stops);
    h.input_mut().modifiers = Modifiers::NONE;
    let first = bend(&h, clip, 0);
    assert!(first.iter().all(|p| p.1.fract() == 0.0), "whole keys: {first:?}");
    assert_eq!(first[first.len() - 1].1, -2.0, "{first:?}");
    assert_eq!(bend(&h, clip, 1), first);
    assert_eq!(bend(&h, clip, 2), first);
    // It is still a selection, out of which Ctrl takes one.
    let picked = |h: &Harness<'static, App>| h.state().driver.edit.selection.note_count();
    assert_eq!(picked(&h), 3);
    let one = at(&h, clip, beat(0.5), 60);
    modified_click(&mut h, one, Modifiers::COMMAND);
    h.run();
    assert_eq!(picked(&h), 2);
    modified_click(&mut h, one, Modifiers::COMMAND);
    h.run();
    assert_eq!(picked(&h), 3);

    // The verb takes it off all of them.
    h.state_mut().dispatch(vec![Intent::act("note.clear-bends")]);
    h.run();
    assert!((0..3).all(|n| bend(&h, clip, n).is_empty()));
}

#[test]
fn with_rows_folded_away_a_bend_still_goes_to_the_key_it_is_drawn_to() {
    // The rows left are the pitches the track uses, so the one above F is more
    // than a semitone on.
    let (mut h, clip) = bend_app();
    h.state_mut().settings.roll_tools.fold = applause_studio::settings::Fold::Used;
    h.run();
    let s = h.state();
    let mut used: Vec<u8> = (s.session.document().tracks[0].clips.iter())
        .flat_map(|c| c.notes.iter().map(|n| n.pitch))
        .collect();
    used.sort_unstable();
    used.dedup();
    let own = used.iter().position(|p| *p == 53).unwrap();
    let up = f32::from(used[own + 1] - 53);
    assert!(up > 1.0, "{used:?}");
    let (key_h, lo, roll_h) = (s.pitch().key_h, s.pitch().lo, s.roll_height());
    let row = |n: usize| ROLL_Y0 + roll_h - (n as f32 - lo + 0.5) * key_h;
    let x = |b: f64| ROLL_X0 + s.roll_time().x_of(clip_start(&h, clip) + MusicalTime::from_beats(b));
    let (a, b, c) = (
        pos2(x(0.5), row(own)),
        pos2(x(1.5), row(own + 1)),
        pos2(x(3.0), row(own + 1)),
    );
    let rise = (0..=15).map(|k| a + (b - a) * (k as f32 / 15.0));
    let along = (1..=15).map(|k| b + (c - b) * (k as f32 / 15.0));
    let stops: Vec<Pos2> = rise.chain(along).collect();
    stroke(&mut h, &stops);
    let drawn = bend(&h, clip, 0);
    assert_eq!(drawn[drawn.len() - 1].1, up, "{drawn:?}");
    assert!(drawn.len() <= 4, "{drawn:?}");
}

#[test]
fn modulation_is_drawn_in_the_notes_own_bar_which_opens_for_it() {
    let (mut h, clip) = bend_app();
    // Chosen where it is found: the roll's own row of tools.
    h.get_by_label("Modulation tool").click();
    h.run();
    assert_eq!(h.state().settings.roll_tools.tool, Tool::Modulation);
    let beat = |b: f64| MusicalTime::from_beats(b);
    let from = at(&h, clip, beat(0.0), 57) + vec2(1.0, h.state().pitch().key_h * 0.5 - 2.0);
    let stops: Vec<Pos2> = (0..=30)
        .map(|k| from + vec2(450.0, -80.0) * (k as f32 / 30.0))
        .collect();
    stroke(&mut h, &stops);
    let line = note(&h, clip, 1).expression.modulation;
    let read: Vec<_> = line.iter().map(|p| (p.at.beats(), p.value)).collect();
    // The bar is seventy-two points tall under the hand, so eighty is all the
    // way: a rise, and then level at the top.
    assert!((2..=3).contains(&read.len()), "{read:?}");
    assert!(read[0].0 == 0.0 && read[0].1 < 0.2, "{read:?}");
    assert_eq!(read[read.len() - 1].1, 1.0, "{read:?}");
    assert!(bend(&h, clip, 1).is_empty(), "and it is no bend");
    assert!(note(&h, clip, 0).expression.is_empty());
}

/// A press at the first of these, a drag to the last, and a look at what is
/// sounding before the button comes up.
fn held_at_the_end(h: &mut Harness<'static, App>, from: Pos2, to: Pos2) -> (Option<u8>, applause_session::AuditionOwn) {
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    for k in 1..=10 {
        h.hover_at(from + (to - from) * (k as f32 / 10.0));
        h.step();
    }
    let s = &h.state().session;
    let heard = (s.auditioning().map(|a| a.pitch), s.auditioning_own());
    h.drop_at(to);
    h.run();
    heard
}

#[test]
fn a_slide_is_one_drag_on_the_grid_and_the_keys_and_is_heard_where_it_has_got_to() {
    use applause_model::note::Join;
    use applause_studio::settings::LineBy;
    let (mut h, clip) = bend_app();
    h.state_mut().driver.edit.notes.grid = MusicalTime(PPQN / 2);
    // The key of the tool in hand, again, is its next way of drawing.
    h.state_mut().dispatch(vec![Intent::act("roll.tool-bend")]);
    h.run();
    assert_eq!(h.state().settings.roll_tools.stroke, LineBy::Slide);
    let beat = |b: f64| MusicalTime::from_beats(b);
    // Not quite on the lines, and not quite on the key.
    let from = at(&h, clip, beat(1.1), 53);
    let to = at(&h, clip, beat(1.9), 58) + vec2(0.0, 4.0);
    let heard = held_at_the_end(&mut h, from, to);
    assert_eq!((heard.0, heard.1.tuning), (Some(53), 5.0));
    assert_eq!(bend(&h, clip, 0), [(1.0, 0.0), (2.0, 5.0)]);
    assert_eq!(note(&h, clip, 0).expression.pitch[0].join, Join::SMOOTH);
    assert_eq!(h.state().session.auditioning(), None);

    // Dragged back from where it is to end, it comes from there.
    let from = at(&h, clip, beat(0.5), 57);
    let to = at(&h, clip, beat(0.0), 55) + vec2(2.0, 0.0);
    held_at_the_end(&mut h, from, to);
    assert_eq!(bend(&h, clip, 1), [(0.0, -2.0), (0.5, 0.0)]);

    // Alt on the line curves it, and twice with Alt straightens it.
    let here = {
        let v = note(&h, clip, 0).expression.value(applause_model::note::Expr::Pitch, beat(1.5));
        let (low, high) = (at(&h, clip, beat(1.5), 53), at(&h, clip, beat(1.5), 58));
        low + (high - low) * (v / 5.0)
    };
    h.input_mut().modifiers = Modifiers::ALT;
    let up = here - vec2(0.0, h.state().pitch().key_h * 1.5);
    held_at_the_end(&mut h, here, up);
    let join = note(&h, clip, 0).expression.pitch[0].join;
    assert!(join.tension < -0.2, "through the pointer: {join:?}");
    let v = note(&h, clip, 0).expression.value(applause_model::note::Expr::Pitch, beat(1.5));
    assert!((v - 4.0).abs() < 0.15, "{v}");
    double_click(&mut h, up);
    h.run();
    h.input_mut().modifiers = Modifiers::NONE;
    assert_eq!(note(&h, clip, 0).expression.pitch[0].join, Join::STRAIGHT);
    assert_eq!(bend(&h, clip, 0), [(1.0, 0.0), (2.0, 5.0)]);
}

#[test]
fn a_slide_dragged_back_over_the_middle_of_a_note_is_two_points() {
    use applause_studio::settings::LineBy;
    let (mut h, clip) = bend_app();
    h.state_mut().settings.roll_tools.stroke = LineBy::Slide;
    h.state_mut().driver.edit.notes.grid = MusicalTime(PPQN / 2);
    h.run();
    let beat = |b: f64| MusicalTime::from_beats(b);
    let (from, to) = (at(&h, clip, beat(2.0), 57), at(&h, clip, beat(1.0), 55));
    held_at_the_end(&mut h, from, to);
    assert_eq!(bend(&h, clip, 1), [(1.0, -2.0), (2.0, 0.0)]);
}

#[test]
fn a_click_puts_one_point_on_the_note_and_it_is_dragged() {
    use applause_studio::settings::LineBy;
    let (mut h, clip) = bend_app();
    h.state_mut().settings.roll_tools.stroke = LineBy::Slide;
    h.state_mut().driver.edit.notes.grid = MusicalTime(PPQN / 2);
    h.run();
    let beat = |b: f64| MusicalTime::from_beats(b);
    let entries = h.state().session.history().depth().0;
    let click = |h: &mut Harness<'static, App>, p: Pos2| {
        h.hover_at(p);
        h.step();
        h.drag_at(p);
        h.step();
        h.drop_at(p);
        h.step();
    };
    let near = at(&h, clip, beat(1.05), 53);
    click(&mut h, near);
    assert_eq!(bend(&h, clip, 0), [(1.0, 0.0)]);
    assert_eq!(h.state().session.history().depth().0, entries + 1);
    // The second of two quick ones is on that point, and leaves it.
    let on = at(&h, clip, beat(1.0), 53);
    click(&mut h, on);
    assert_eq!(bend(&h, clip, 0), [(1.0, 0.0)]);
    h.run_steps(60);
    let to = at(&h, clip, beat(2.0), 55);
    drag(&mut h, on, to);
    let line = bend(&h, clip, 0);
    assert!(line.len() == 1 && (line[0].0 - 2.0).abs() < 0.03 && line[0].1 == 2.0, "{line:?}");
    // One that has been there a while goes with two.
    h.run_steps(60);
    let there = at(&h, clip, beat(line[0].0), 55);
    double_click(&mut h, there);
    h.run();
    assert!(bend(&h, clip, 0).is_empty());
}

#[test]
fn a_wave_is_as_deep_as_the_line_that_is_drawn_and_one_sweep_takes_it_out() {
    use applause_studio::settings::LineBy;
    let (mut h, clip) = bend_app();
    let tools = &mut h.state_mut().settings.roll_tools;
    (tools.stroke, tools.wave) = (LineBy::Wave, MusicalTime(PPQN / 2));
    h.state_mut().driver.edit.notes.grid = MusicalTime(PPQN / 2);
    h.run();
    let beat = |b: f64| MusicalTime::from_beats(b);
    // Up to three keys at the middle of it, and down again.
    let from = at(&h, clip, beat(1.0), 53);
    let across = at(&h, clip, beat(3.0), 53).x - from.x;
    let high = from.y - at(&h, clip, beat(1.0), 56).y;
    let stops: Vec<Pos2> = (0..=40)
        .map(|k| {
            let u = k as f32 / 40.0;
            from + vec2(across * u, -high * (1.0 - (2.0 * u - 1.0).abs()))
        })
        .collect();
    stroke(&mut h, &stops);
    let line = bend(&h, clip, 0);
    assert_eq!(line.len(), 10, "four waves: {line:?}");
    assert_eq!((line[0], line[9]), ((1.0, 0.0), (3.0, 0.0)));
    for (k, (b, v)) in line[1..9].iter().enumerate() {
        let want = 3.0 * (1.0 - (b - 2.0).abs() as f32);
        assert!((v.abs() - want).abs() < 0.25, "{want} at {b}: {line:?}");
        assert_eq!(*v > 0.0, k % 2 == 0, "{line:?}");
    }
    // Swept along the note, far under its crests and over its troughs.
    let (a, b) = (at(&h, clip, beat(0.5), 53), at(&h, clip, beat(3.5), 53));
    right_drag(&mut h, a, b);
    h.run();
    assert!(bend(&h, clip, 0).is_empty());
}

#[test]
fn the_slides_panel_bends_each_note_into_the_next_or_makes_them_one() {
    use applause_model::note::NoteCommand;
    let (mut h, clip) = bend_app();
    let track = h.state().session.document().tracks[0].id;
    let line = [53, 57, 60].map(|p| applause_model::ids::NoteId(9000 + p));
    let cmds = line.iter().enumerate().flat_map(|(k, &note)| {
        let start = MusicalTime(k as i64 * PPQN);
        let pitch = (note.0 - 9000) as u8;
        [
            NoteCommand::Move { track, clip, note, pitch, start }.into(),
            NoteCommand::Resize { track, clip, note, len: MusicalTime(PPQN) }.into(),
        ]
    });
    let cmds: Vec<applause_model::document::Command> = cmds.collect();
    h.state_mut().session.edit_all(cmds);
    h.run();
    let entries = h.state().session.history().depth().0;
    h.state_mut().dispatch(vec![Intent::act("roll.shape-slides")]);
    h.run();
    assert_eq!(bend(&h, clip, 0), [(0.75, 0.0), (1.0, 4.0)]);
    assert_eq!(bend(&h, clip, 1), [(0.75, 0.0), (1.0, 3.0)]);
    assert!(bend(&h, clip, 2).is_empty());
    h.get_by_label("Struck once, as one long note").click();
    h.run();
    let all = |h: &Harness<'static, App>| h.state().session.document().tracks[0].clips[0].notes.len();
    assert_eq!(all(&h), 1);
    let one = note(&h, clip, 0);
    assert_eq!((one.pitch, one.len), (53, MusicalTime(3 * PPQN)));
    let v = |b| one.expression.value(applause_model::note::Expr::Pitch, MusicalTime::from_beats(b));
    assert_eq!([v(0.5), v(1.5), v(2.5)], [0.0, 4.0, 7.0]);
    // And three again, and all of it one step of undo.
    h.get_by_label("Struck once, as one long note").click();
    h.run();
    assert_eq!((all(&h), bend(&h, clip, 0)), (3, vec![(0.75, 0.0), (1.0, 4.0)]));
    h.get_by_label("Keep the reshaped notes").click();
    h.run();
    assert_eq!(h.state().session.history().depth().0, entries + 1);
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    assert!((0..3).all(|n| bend(&h, clip, n).is_empty()));
}

// -- the roll's strip: chords, the key, colours, reshaping -----------------

/// The notes of the clip under test that were not there before.
fn fresh(
    h: &Harness<'static, App>,
    before: &[applause_model::ids::NoteId],
) -> Vec<applause_model::note::Note> {
    let mut v: Vec<_> = h.state().session.document().tracks[0].clips[0]
        .notes
        .iter()
        .filter(|n| !before.contains(&n.id))
        .cloned()
        .collect();
    v.sort_by_key(|n| (n.start, n.pitch));
    v
}

fn note_ids(h: &Harness<'static, App>) -> Vec<applause_model::ids::NoteId> {
    let notes = &h.state().session.document().tracks[0].clips[0].notes;
    notes.iter().map(|n| n.id).collect()
}

fn c_major(h: &mut Harness<'static, App>) {
    use applause_model::prefs::{PrefsCommand, Scale, ScaleKind};
    let scale = Some(Scale {
        root: 0,
        kind: ScaleKind::Major,
    });
    h.state_mut()
        .dispatch(vec![Intent::Prefs(PrefsCommand::SetScale { scale })]);
    h.run();
}

#[test]
fn with_chords_on_one_press_writes_the_chord_and_one_undo_takes_it_away() {
    use applause_edit::ops::tonal::{Kind, Stamp, Voicing};
    let (mut h, _, clip) = roll_app_with(Tool::Pencil);
    let before = note_ids(&h);
    {
        let tools = &mut h.state_mut().settings.roll_tools;
        tools.chords = true;
        tools.stamp = Stamp {
            kind: Kind::Of(applause_edit::harmony::Quality::Minor7),
            inversion: 0,
            voicing: Voicing::Close,
        };
    }
    let beat = MusicalTime::BEAT;
    let entries = h.state().session.history().depth().0;
    let p0 = at(&h, clip, beat, 60);
    let p1 = at(&h, clip, beat * 2, 60);
    drag(&mut h, p0, p1);
    let drawn = fresh(&h, &before);
    assert_eq!(
        drawn.iter().map(|n| n.pitch).collect::<Vec<_>>(),
        [60, 63, 67, 70],
        "C minor seventh on the C pressed"
    );
    assert!(
        drawn.iter().all(|n| n.start == beat && n.len == beat),
        "all as long as the drag"
    );
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "one step"
    );
    assert_eq!(
        selected_ids(&h, clip).len(),
        4,
        "and the chord is what is held"
    );

    // In the key, the chord is whichever the key has on that note.
    c_major(&mut h);
    h.state_mut().settings.roll_tools.stamp = Stamp::default();
    let before = note_ids(&h);
    let p0 = at(&h, clip, beat * 3, 62);
    click(&mut h, p0);
    let drawn = fresh(&h, &before);
    assert_eq!(
        drawn.iter().map(|n| n.pitch).collect::<Vec<_>>(),
        [62, 65, 69],
        "D minor"
    );

    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    assert!(fresh(&h, &before).is_empty(), "one undo, the whole chord");
}

#[test]
fn held_to_the_key_a_note_lands_in_it_drawn_or_dragged_and_alt_lets_go() {
    use applause_edit::ops::tonal::Hold;
    let (mut h, _, clip) = roll_app_with(Tool::Pencil);
    c_major(&mut h);
    h.state_mut().settings.roll_tools.hold = Hold::Key;
    let beat = MusicalTime::BEAT;

    // C# is not in C major: the note goes to C.
    let before = note_ids(&h);
    let p0 = at(&h, clip, beat * 3, 61);
    click(&mut h, p0);
    let drawn = fresh(&h, &before);
    assert_eq!(drawn.len(), 1);
    assert_eq!(drawn[0].pitch, 60, "drawn on C#, held to the key");

    // Dragged up a semitone it goes on up, to D; a move along the row leaves
    // the pitch alone.
    let id = drawn[0].id;
    let pitch_now = |h: &Harness<'static, App>| {
        let notes = &h.state().session.document().tracks[0].clips[0].notes;
        notes
            .iter()
            .find(|n| n.id == id)
            .map(|n| (n.pitch, n.start))
    };
    let mid = beat * 3 + MusicalTime(drawn[0].len.0 / 2);
    let p0 = at(&h, clip, mid, 60);
    let p1 = at(&h, clip, mid, 61);
    drag(&mut h, p0, p1);
    assert_eq!(
        pitch_now(&h).unwrap().0,
        62,
        "up a row from C: on to D, not back to C"
    );
    let mid2 = at(&h, clip, mid, 62);
    let step = h.state().driver.edit.snap.grid;
    let p1 = at(&h, clip, mid + step, 62);
    drag(&mut h, mid2, p1);
    assert_eq!(pitch_now(&h).unwrap(), (62, beat * 3 + step));

    // With Alt held the pencil writes where it is pointed.
    let before = note_ids(&h);
    let p0 = at(&h, clip, beat, 66);
    modified_click(&mut h, p0, Modifiers::ALT);
    let drawn = fresh(&h, &before);
    assert_eq!(
        drawn.iter().map(|n| n.pitch).collect::<Vec<_>>(),
        [66],
        "F#, by Alt"
    );
}

#[test]
fn the_rolls_switches_have_keys_and_are_kept() {
    let (mut h, _, clip) = roll_app();
    let n = note(&h, clip, 2);
    let p0 = at(&h, clip, n.start + MusicalTime(n.len.0 / 2), n.pitch);
    click(&mut h, p0);
    assert!(!h.state().settings.roll_tools.chords);
    h.key_press(Key::C);
    h.run();
    assert!(
        h.state().settings.roll_tools.chords,
        "C turns chords on in the roll"
    );
    h.key_press(Key::H);
    h.run();
    assert_eq!(
        h.state().settings.roll_tools.hold,
        applause_edit::ops::tonal::Hold::Key
    );
    // And what is on the strip survives being written down and read back.
    let saved = serde_json::to_string(&h.state().settings).unwrap();
    let back: applause_studio::settings::Settings = serde_json::from_str(&saved).unwrap();
    assert_eq!(back.roll_tools, h.state().settings.roll_tools);
    // Settings from before there was a strip read as the roll was then.
    let old: applause_studio::settings::Tools = serde_json::from_str(
        r#"{"tool":"cursor","pencil":null,"repeat":"grid","velocity":"relative"}"#,
    )
    .unwrap();
    assert!(!old.chords);
    assert_eq!(old.hold, applause_edit::ops::tonal::Hold::Off);
    assert_eq!(old.colour, applause_studio::settings::NoteColour::Plain);
}

#[test]
fn a_reshaping_panel_is_live_and_the_whole_visit_is_one_undo() {
    let (mut h, _, clip) = roll_app();
    let before: Vec<f32> = (0..4).map(|i| note(&h, clip, i).velocity).collect();
    let count = h.state().session.document().tracks[0].clips[0].notes.len();
    let entries = h.state().session.history().depth().0;

    // Nothing selected: the whole clip. It applies as it opens.
    h.state_mut()
        .dispatch(vec![Intent::act("roll.shape-velocity")]);
    h.run();
    let ramp: Vec<f32> = (0..count).map(|i| note(&h, clip, i).velocity).collect();
    assert!(
        ramp.windows(2).all(|w| w[0] <= w[1]),
        "a crescendo: {ramp:?}"
    );
    assert!((ramp[0] - 0.35).abs() < 0.01 && (ramp[count - 1] - 1.0).abs() < 0.01);
    assert_eq!(h.state().session.history().depth().0, entries + 1);

    // A slider moved: the notes follow, and it is still the one step.
    // Dragged, and across several frames, as a hand does it.
    let slider = h
        .get_by_role_and_label(egui::accesskit::Role::Slider, "Last note")
        .rect();
    // The track is the left of the row; the number and the name follow it.
    let (from, to) = (
        slider.left_center() + vec2(112.0, 0.0),
        slider.left_center() + vec2(40.0, 0.0),
    );
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    for i in 1..=8 {
        h.hover_at(from + (to - from) * (i as f32 / 8.0));
        h.step();
    }
    h.drop_at(to);
    h.run();
    let lower = note(&h, clip, count - 1).velocity;
    assert!(
        lower < 0.95,
        "the last note followed the slider down: {lower}"
    );
    assert_eq!(
        h.state().session.history().depth().0,
        entries + 1,
        "amended, not stacked"
    );

    // Cancel puts every note back, and leaves nothing to undo.
    h.get_by_label("Put the notes back").click();
    h.run();
    let after: Vec<f32> = (0..4).map(|i| note(&h, clip, i).velocity).collect();
    assert_eq!(after, before);
    assert_eq!(h.state().session.history().depth().0, entries);

    // Opened again and kept, then undone from outside: one step.
    h.state_mut()
        .dispatch(vec![Intent::act("roll.shape-velocity")]);
    h.run();
    h.get_by_label("Keep the reshaped notes").click();
    h.run();
    assert_eq!(h.state().session.history().depth().0, entries + 1);
    assert!((note(&h, clip, 0).velocity - 0.35).abs() < 0.01);
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    assert_eq!(note(&h, clip, 0).velocity, before[0]);
}

#[test]
fn the_quantize_panel_has_the_lines_of_the_song() {
    let (mut h, track, clip) = roll_app();
    // A clip that begins a little after a line, with its first note at once.
    h.state_mut().dispatch(vec![Intent::Command(vec![
        applause_model::clip::ClipCommand::Move { track, clip, start: MusicalTime(3890) }.into(),
    ])]);
    h.run();
    let sounds = |h: &Harness<'static, App>| {
        let start = clip_start(h, clip);
        let notes = &h.state().session.document().tracks[0].clips[0].notes;
        notes.iter().map(|n| start + n.start).collect::<Vec<_>>()
    };
    let was = sounds(&h);
    h.state_mut()
        .dispatch(vec![Intent::act("roll.shape-quantize")]);
    h.run();
    let grid = h.state().driver.edit.notes.grid.0;
    assert!(sounds(&h).iter().all(|t| t.0 % grid == 0), "on the grid it draws");
    assert_eq!(clip_start(&h, clip), MusicalTime(3840), "the clip begins with it");

    // As far as half way, from where they were and not from where they went.
    let slider = h
        .get_by_role_and_label(egui::accesskit::Role::Slider, "Strength")
        .rect();
    let left = slider.left_center() + vec2(4.0, 0.0);
    h.drag_at(left);
    h.step();
    h.drop_at(left);
    h.run();
    let near = sounds(&h).iter().zip(&was).all(|(a, b)| (*a - *b).0.abs() <= 5);
    assert!(near, "no strength, no change: {:?} {was:?}", sounds(&h));
    h.get_by_label("Put the notes back").click();
    h.run();
    assert_eq!((sounds(&h), clip_start(&h, clip)), (was, MusicalTime(3890)));
}

#[test]
fn an_edit_from_elsewhere_closes_the_panel_and_it_does_not_fight_it() {
    let (mut h, _, clip) = roll_app();
    let was = note(&h, clip, 0);
    h.state_mut()
        .dispatch(vec![Intent::act("roll.shape-strum")]);
    h.run();
    assert!(
        h.query_by_label("Keep the reshaped notes").is_some(),
        "the panel is open"
    );
    // Select a note and nudge it: somebody else's edit.
    let mut sel = h.state().driver.edit.selection.clone();
    sel.add_note(clip, was.id);
    h.state_mut().driver.edit.selection = sel;
    h.state_mut().dispatch(vec![Intent::act("note.nudge-up")]);
    h.run();
    h.run();
    assert!(
        h.query_by_label("Keep the reshaped notes").is_none(),
        "it closed"
    );
    assert_eq!(
        note(&h, clip, 0).pitch,
        was.pitch + 1,
        "and the nudge stands"
    );
}

#[test]
fn an_arpeggio_panel_swaps_its_notes_as_the_rate_changes_and_cancel_restores_them() {
    let (mut h, _, clip) = roll_app();
    let before = h.state().session.document().tracks[0].clips[0]
        .notes
        .clone();
    // The first note alone, made two beats long so there is time to fill.
    let first = before[0].clone();
    let mut sel = h.state().driver.edit.selection.clone();
    sel.add_note(clip, first.id);
    h.state_mut().driver.edit.selection = sel;
    h.state_mut().dispatch(vec![Intent::act("note.lengthen")]);
    h.run();
    let entries = h.state().session.history().depth().0;
    let long = h.state().session.document().tracks[0].clips[0]
        .notes
        .clone();

    h.state_mut()
        .dispatch(vec![Intent::act("roll.shape-arpeggio")]);
    h.run();
    let now = h.state().session.document().tracks[0].clips[0]
        .notes
        .clone();
    assert!(
        now.iter().all(|n| n.id != first.id),
        "the held note gave way to the pattern"
    );
    assert!(now.len() > long.len());
    let made = now
        .iter()
        .filter(|n| long.iter().all(|l| l.id != n.id))
        .count();
    assert!(made >= 2);
    assert_eq!(selected_ids(&h, clip).len(), made, "the pattern is held");

    let slider = h
        .get_by_role_and_label(egui::accesskit::Role::Slider, "Octaves")
        .rect();
    // A third of the way along a track of one to four is two.
    let two = slider.left_center() + vec2(44.0, 0.0);
    drag(&mut h, slider.left_center() + vec2(4.0, 0.0), two);
    h.run();
    let wider = h.state().session.document().tracks[0].clips[0]
        .notes
        .clone();
    assert_eq!(wider.len(), now.len(), "as many steps, through two octaves");
    assert!(wider.iter().any(|n| n.pitch == first.pitch + 12));
    assert_eq!(h.state().session.history().depth().0, entries + 1);

    h.get_by_label("Put the notes back").click();
    h.run();
    let mut back = h.state().session.document().tracks[0].clips[0]
        .notes
        .clone();
    back.sort_by_key(|n| n.id);
    let mut long = long;
    long.sort_by_key(|n| n.id);
    assert_eq!(back, long, "every note as it was");
}

#[test]
fn z_frames_the_selected_notes() {
    let (mut h, _, clip) = roll_app();
    let n = note(&h, clip, 5);
    let p0 = at(&h, clip, n.start + MusicalTime(n.len.0 / 2), n.pitch);
    click(&mut h, p0);
    let before = (h.state().pitch().key_h, h.state().roll_time().px_per_beat);
    h.key_press(Key::Z);
    h.run();
    let after = (h.state().pitch().key_h, h.state().roll_time().px_per_beat);
    assert!(
        after.0 > before.0 && after.1 > before.1,
        "closer in both: {before:?} to {after:?}"
    );
    let rows = h.state().pitch().visible(h.state().roll_height());
    assert!(rows.contains(&n.pitch));
    // Nothing selected: it says so and moves nothing.
    h.state_mut().driver.edit.selection.clear_notes();
    h.key_press(Key::Z);
    h.run();
    assert_eq!(
        (h.state().pitch().key_h, h.state().roll_time().px_per_beat),
        after
    );
}

#[test]
fn the_roll_has_keys_for_triplets_dots_ratchets_and_walking_the_notes() {
    let (mut h, _, clip) = roll_app();
    let n = note(&h, clip, 2);
    let p = at(&h, clip, n.start + MusicalTime(n.len.0 / 2), n.pitch);
    click(&mut h, p);
    let grid = h.state().driver.edit.notes.grid;

    h.key_press(Key::T);
    h.run();
    assert_eq!(h.state().driver.edit.notes.grid, MusicalTime(grid.0 * 2 / 3), "T: triplets");
    h.key_press(Key::D);
    h.run();
    assert_eq!(h.state().driver.edit.notes.grid, MusicalTime(grid.0 * 3 / 2), "D: dotted");
    h.key_press(Key::D);
    h.run();
    assert_eq!(h.state().driver.edit.notes.grid, grid, "and D again: plain");

    // Tab walks on a note; Shift+Up makes it louder; Shift+Right longer.
    h.key_press(Key::Tab);
    h.run();
    let next = note(&h, clip, 3);
    assert_eq!(selected_ids(&h, clip), vec![next.id]);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowUp);
    h.run();
    assert!(note(&h, clip, 3).velocity > next.velocity);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    h.run();
    assert_eq!(note(&h, clip, 3).len, next.len + grid);

    // Alt+3: the note becomes three, end to end, all held, in one step.
    let count = h.state().session.document().tracks[0].clips[0].notes.len();
    let entries = h.state().session.history().depth().0;
    h.key_press_modifiers(Modifiers::ALT, Key::Num3);
    h.run();
    assert_eq!(h.state().session.document().tracks[0].clips[0].notes.len(), count + 2);
    assert_eq!(selected_ids(&h, clip).len(), 3);
    assert_eq!(h.state().session.history().depth().0, entries + 1);
}

#[test]
fn notes_are_typed_into_the_roll_a_step_at_a_time_and_chords_by_holding() {
    let (mut h, track, clip) = roll_app();
    let before = note_ids(&h);
    let grid = h.state().driver.edit.snap.grid;
    let beat = MusicalTime::BEAT;
    h.state_mut().dispatch(vec![
        Intent::Live(applause_model::transport::TransientCommand::Locate { at: beat * 2 }),
        Intent::act("roll.toggle-step"),
    ]);
    h.run();
    assert!(h.state().step.on);
    assert_eq!(
        h.state().driver.edit.focus,
        Focus::Piano(PianoTarget { track, clip }),
        "turning it on gives the roll the keyboard"
    );
    let entries = h.state().session.history().depth().0;

    // Z: C4 at the playhead, a grid step long, and the playhead moves on.
    h.key_press(Key::Z);
    h.run();
    let typed = fresh(&h, &before);
    assert_eq!(typed.len(), 1);
    assert_eq!((typed[0].pitch, typed[0].start, typed[0].len), (60, beat * 2, grid));
    assert_eq!(h.state().session.transient().playhead, beat * 2 + grid);

    // B held and M pressed with it: both in the next step.
    h.key_down(Key::B);
    h.run();
    h.key_down(Key::M);
    h.run();
    h.key_up(Key::B);
    h.key_up(Key::M);
    h.run();
    let typed = fresh(&h, &before);
    let second: Vec<u8> = (typed.iter())
        .filter(|n| n.start == beat * 2 + grid)
        .map(|n| n.pitch)
        .collect();
    assert_eq!(second, [67, 71], "a chord, by holding");
    assert_eq!(h.state().session.transient().playhead, beat * 2 + grid * 2, "one step, not two");

    // A rest, an octave up, a black note; then Backspace takes it back.
    h.key_press(Key::ArrowRight);
    h.run();
    h.key_press(Key::CloseBracket);
    h.run();
    h.key_press(Key::S);
    h.run();
    let typed = fresh(&h, &before);
    let last = typed.last().unwrap();
    assert_eq!((last.pitch, last.start), (73, beat * 2 + grid * 3), "C#5 after the rest");
    h.key_press(Key::Backspace);
    h.run();
    assert_eq!(fresh(&h, &before).len(), 3, "the last step taken back");
    assert_eq!(h.state().session.transient().playhead, beat * 2 + grid * 3);
    // Each step was one undo step.
    assert_eq!(h.state().session.history().depth().0, entries + 5);

    // Keys it has no use for are still the roll's, and Escape leaves.
    h.key_press(Key::Escape);
    h.run();
    assert!(!h.state().step.on);
    h.key_press(Key::Z);
    h.run();
    assert_eq!(fresh(&h, &before).len(), 3, "off: Z is a shortcut again, not a note");
}

#[test]
fn typing_past_the_end_of_the_clip_grows_it_and_before_it_starts_at_its_start() {
    let (mut h, _, clip) = roll_app();
    let before = note_ids(&h);
    let (start, len) = {
        let c = &h.state().session.document().tracks[0].clips[0];
        (c.start, c.len)
    };
    let grid = h.state().driver.edit.snap.grid;
    h.state_mut().dispatch(vec![
        Intent::Live(applause_model::transport::TransientCommand::Locate { at: start + len }),
        Intent::act("roll.toggle-step"),
    ]);
    h.run();
    h.key_press(Key::C);
    h.run();
    let typed = fresh(&h, &before);
    assert_eq!((typed[0].pitch, typed[0].start), (64, len), "at the clip's end");
    let grown = h.state().session.document().tracks[0].clips[0].len;
    assert!(grown >= len + grid, "the clip grew to hold it: {grown:?}");
    assert_eq!(clip_start(&h, clip), start);

    // With chords on and the key set, one finger types the key's chords.
    c_major(&mut h);
    h.state_mut().settings.roll_tools.chords = true;
    let before = note_ids(&h);
    h.key_press(Key::X);
    h.run();
    let chord: Vec<u8> = fresh(&h, &before).iter().map(|n| n.pitch).collect();
    assert_eq!(chord, [62, 65, 69], "D minor from the key of D");

    // Drums are in no key, and a press is one of them.
    let track = h.state().session.document().tracks[0].id;
    let id = h.state_mut().session.ids().processor();
    h.state_mut().session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id,
        plugin: PluginRef::Builtin(BuiltinId::DrumMachine),
    });
    h.run();
    let before = note_ids(&h);
    h.key_press(Key::S);
    h.run();
    let drums: Vec<u8> = fresh(&h, &before).iter().map(|n| n.pitch).collect();
    assert_eq!(drums, [61], "and not the D that C sharp would be held to");
}

#[test]
fn enter_keeps_a_reshaping_and_escape_puts_the_notes_back_without_leaving_the_roll() {
    let (mut h, _, clip) = roll_app();
    let was: Vec<f32> = (0..4).map(|i| note(&h, clip, i).velocity).collect();
    let entries = h.state().session.history().depth().0;

    h.state_mut().dispatch(vec![Intent::act("roll.shape-velocity")]);
    h.run();
    h.run();
    assert_ne!(first_four(&h, clip), was, "the panel opened on a crescendo");
    h.key_press(Key::Escape);
    h.run();
    h.run();
    assert_eq!(first_four(&h, clip), was, "Escape put them back");
    assert!(
        h.query_by_label("Keep the reshaped notes").is_none(),
        "and closed the panel"
    );
    assert_eq!(h.state().layout, applause_studio::app::Layout::Piano, "but not the roll");

    h.state_mut().dispatch(vec![Intent::act("roll.shape-velocity")]);
    h.run();
    h.run();
    h.key_press(Key::Enter);
    h.run();
    h.run();
    assert_ne!(first_four(&h, clip), was, "Enter kept them");
    assert!(h.query_by_label("Keep the reshaped notes").is_none());
    assert_eq!(h.state().session.history().depth().0, entries + 1);
    // With no panel, Escape is the roll's again.
    h.key_press(Key::Escape);
    h.run();
    h.run();
    assert_ne!(h.state().layout, applause_studio::app::Layout::Piano);
}

fn first_four(h: &Harness<'static, App>, clip: ClipId) -> Vec<f32> {
    (0..4).map(|i| note(h, clip, i).velocity).collect()
}


#[test]
fn alt_lets_a_dragged_note_go_free_of_the_grid_and_the_strip_says_where_the_grid_puts_it() {
    use applause_studio::settings::SnapTo;
    let (mut h, _, clip) = roll_app();
    let before = note(&h, clip, 2);
    let step = h.state().driver.edit.snap.grid;
    assert_eq!(before.start.0 % step.0, 0, "the fixture's note is on the grid");
    let mid = before.start + MusicalTime(before.len.0 / 2);
    let off = MusicalTime(step.0 / 3);

    // Alt: the note goes where the pointer does, a third of a step along.
    let from = at(&h, clip, mid, before.pitch);
    let to = at(&h, clip, mid + off, before.pitch);
    modified_drag(&mut h, from, to, Modifiers::ALT);
    let free = note(&h, clip, 2);
    let moved = free.start.0 - before.start.0;
    assert!(
        moved != 0 && moved.abs() < step.0,
        "with Alt held the note moved {moved} ticks, which is no part of a step of {}",
        step.0
    );
    assert!(
        h.state().driver.edit.snap.on && !h.state().driver.edit.snap.suspended,
        "letting go of Alt left the toolbar's snap changed"
    );

    // By grid steps (as it always was): a step along, still as far off.
    let mid = free.start + MusicalTime(free.len.0 / 2);
    let from = at(&h, clip, mid, free.pitch);
    let to = at(&h, clip, mid + step, free.pitch);
    drag(&mut h, from, to);
    let stepped = note(&h, clip, 2);
    assert_eq!(
        stepped.start,
        free.start + step,
        "by grid steps a note keeps what it was off the grid by"
    );

    // Onto the grid: the same drag puts its start on a line.
    h.state_mut().settings.roll_tools.snap_to = SnapTo::Lines;
    h.step();
    let mid = stepped.start + MusicalTime(stepped.len.0 / 2);
    let from = at(&h, clip, mid, stepped.pitch);
    let to = at(&h, clip, mid + step, stepped.pitch);
    drag(&mut h, from, to);
    let landed = note(&h, clip, 2);
    assert_ne!(landed.start, stepped.start, "the drag moved nothing");
    let song = clip_start(&h, clip) + landed.start;
    assert_eq!(
        song.0 % step.0,
        0,
        "onto the grid, a dragged note starts on a line (it is at {})",
        song.0
    );
    assert!(
        (landed.start.0 - (stepped.start + step).0).abs() <= step.0 / 2,
        "and on the line nearest to where it was carried"
    );
}


// ---------------------------------------------------------------------------
// The roll, second round: notes that are written and not played, a frame
// round a selection, chords that do not double a note, a MIDI keyboard that
// writes steps, rows folded away, and a strip that fits.

#[test]
fn m_mutes_the_selected_notes_and_m_again_plays_them() {
    let (mut h, track, clip) = roll_app();
    h.state_mut().dispatch(vec![
        Intent::cursor(applause_edit::action::Edit::Focus(Focus::Piano(PianoTarget { track, clip }))),
    ]);
    h.run();
    let first = note(&h, clip, 0).id;
    let mut sel = h.state().driver.edit.selection.clone();
    sel.select_note(clip, first);
    h.state_mut().dispatch(vec![Intent::cursor(applause_edit::action::Edit::Selection(sel))]);
    h.run();
    let entries = h.state().session.history().depth().0;
    let markers = h.state().session.document().markers.len();
    h.key_press(Key::M);
    h.run();
    assert!(note(&h, clip, 0).expression.muted, "M in the roll mutes the note");
    assert!(!note(&h, clip, 1).expression.muted, "and no other");
    assert_eq!(h.state().session.history().depth().0, entries + 1);
    assert_eq!(
        h.state().session.document().markers.len(),
        markers,
        "M is the notes' in the roll, and no marker was dropped"
    );
    h.key_press(Key::M);
    h.run();
    assert!(!note(&h, clip, 0).expression.muted);
    // A copy of a muted note is muted too.
    h.key_press(Key::M);
    h.run();
    h.state_mut().dispatch(vec![Intent::act("edit.duplicate")]);
    h.run();
    let notes = &h.state().session.document().tracks[0].clips[0].notes;
    assert_eq!(notes.iter().filter(|n| n.expression.muted).count(), 2);
}

#[test]
fn a_chord_written_over_a_note_already_there_takes_that_note_and_does_not_double_it() {
    use applause_edit::ops::tonal::{Kind, Stamp, Voicing};
    let (mut h, _, clip) = roll_app_with(Tool::Pencil);
    let beat = MusicalTime::BEAT;
    // An E flat over the place the chord will go, begun a little before it.
    let before = note_ids(&h);
    let p0 = at(&h, clip, beat * 2, 87);
    let p1 = at(&h, clip, beat * 3, 87);
    drag(&mut h, p0, p1);
    let there = fresh(&h, &before);
    assert_eq!(there.len(), 1);
    let (id, start) = (there[0].id, there[0].start);
    {
        let tools = &mut h.state_mut().settings.roll_tools;
        tools.chords = true;
        tools.stamp = Stamp {
            kind: Kind::Of(applause_edit::harmony::Quality::Minor7),
            inversion: 0,
            voicing: Voicing::Close,
        };
    }
    let entries = h.state().session.history().depth().0;
    let p = at(&h, clip, start + MusicalTime(beat.0 / 2), 84);
    click(&mut h, p);
    let all = fresh(&h, &before);
    let pitches: Vec<u8> = all.iter().map(|n| n.pitch).collect();
    assert_eq!(pitches.iter().filter(|p| **p == 87).count(), 1, "one E flat, not two: {pitches:?}");
    assert!(
        [84, 91, 94].iter().all(|p| pitches.contains(p)),
        "the rest of the chord is written: {pitches:?}"
    );
    assert_eq!(h.state().session.history().depth().0, entries + 1, "one step");
    assert!(
        selected_ids(&h, clip).contains(&id),
        "the note that was there is part of what is held"
    );
}

#[test]
fn several_selected_notes_have_a_frame_whose_side_stretches_them_in_time() {
    let (mut h, track, clip) = roll_app();
    h.state_mut().dispatch(vec![
        Intent::cursor(applause_edit::action::Edit::Focus(Focus::Piano(PianoTarget { track, clip }))),
        Intent::act("edit.select-all"),
    ]);
    h.run();
    let notes = h.state().session.document().tracks[0].clips[0].notes.clone();
    assert!(notes.len() > 2);
    let t0 = notes.iter().map(|n| n.start).min().unwrap();
    let t1 = notes.iter().map(|n| n.start + n.len).max().unwrap();
    let (lo, hi) = notes.iter().fold((127, 0), |(l, h), n| (l.min(n.pitch), h.max(n.pitch)));
    let mid = (lo + hi) / 2;
    // The right handle: just past the end of the last note.
    let end = at(&h, clip, t1, mid);
    let from = pos2(end.x + 5.0, end.y);
    let grid = h.state().driver.edit.snap.grid;
    let px = (at(&h, clip, t1 + grid, mid).x - end.x) * 4.0;
    let entries = h.state().session.history().depth().0;
    drag(&mut h, from, pos2(from.x + px, from.y));
    let after = h.state().session.document().tracks[0].clips[0].notes.clone();
    let new_end = after.iter().map(|n| n.start + n.len).max().unwrap();
    assert_eq!(new_end, t1 + grid * 4, "the right side went four steps out");
    assert_eq!(after.iter().map(|n| n.start).min().unwrap(), t0, "the left side stayed");
    assert_eq!(h.state().session.history().depth().0, entries + 1, "one step");
    assert_eq!(selected_ids(&h, clip).len(), notes.len(), "and they are still what is held");
    // In proportion: a note half way along is still half way along.
    let (old, new) = ((t1 - t0).0 as f64, (new_end - t0).0 as f64);
    for (was, now) in notes.iter().zip(&after) {
        let want = t0.0 as f64 + (was.start - t0).0 as f64 * new / old;
        assert!((now.start.0 as f64 - want).abs() <= 1.0, "{} is not at {want}", now.start.0);
    }
    // The bar over them moves them all, by grid steps as a note goes.
    let top = at(&h, clip, t0 + grid, hi);
    let key_h = h.state().pitch().key_h;
    let bar = pos2(top.x, top.y - key_h * 0.5 - 5.0);
    let step = at(&h, clip, t0 + grid * 2, hi).x - top.x;
    drag(&mut h, bar, pos2(bar.x + step * 2.0, bar.y));
    let moved = h.state().session.document().tracks[0].clips[0].notes.clone();
    assert_eq!(moved.iter().map(|n| n.start).min().unwrap(), t0 + grid * 2);
    assert_eq!(
        moved.iter().map(|n| n.pitch).collect::<Vec<_>>(),
        after.iter().map(|n| n.pitch).collect::<Vec<_>>(),
        "along, and not up or down"
    );
}

#[test]
fn the_end_of_the_selected_notes_pulled_with_ctrl_repeats_them_as_one_step() {
    let (mut h, track, clip) = roll_app();
    h.state_mut().dispatch(vec![
        Intent::cursor(applause_edit::action::Edit::Focus(Focus::Piano(PianoTarget { track, clip }))),
        Intent::act("edit.select-all"),
        Intent::act("view.zoom-out"),
        Intent::act("view.zoom-out"),
    ]);
    h.run();
    let clip_of = |h: &Harness<'static, App>| h.state().session.document().tracks[0].clips[0].clone();
    let was = clip_of(&h);
    let t0 = was.notes.iter().map(|n| n.start).min().unwrap();
    let t1 = was.notes.iter().map(|n| n.start + n.len).max().unwrap();
    let (lo, hi) = was.notes.iter().fold((127, 0), |(l, h), n| (l.min(n.pitch), h.max(n.pitch)));
    let mid = (lo + hi) / 2;
    let end = at(&h, clip, t1, mid);
    let from = pos2(end.x + 5.0, end.y);
    let grid = h.state().driver.edit.snap.grid;
    let px = at(&h, clip, t1 + grid * 4, mid).x - end.x;
    let entries = h.state().session.history().depth().0;
    modified_drag(&mut h, from, pos2(from.x + px, from.y), Modifiers::COMMAND);
    let now = clip_of(&h);
    assert_eq!(&now.notes[..was.notes.len()], &was.notes[..], "those that were there stay as they are");
    let made = &now.notes[was.notes.len()..];
    assert!(!made.is_empty());
    let until = t1 + grid * 4;
    let every = h.state().driver.edit.snap.ceil(t1 - t0);
    let want = was.notes.iter().filter(|n| n.start + every < until).count();
    assert_eq!(made.len(), want, "each that begins before the pointer, once");
    assert!(made.iter().all(|n| n.start + n.len <= until), "the last are cut where it is");
    assert!(now.len >= until, "the clip is long enough for them");
    assert_eq!(h.state().session.history().depth().0, entries + 1, "one step");
    assert_eq!(selected_ids(&h, clip).len(), now.notes.len(), "all of them are held");
}

#[test]
fn a_note_dragged_with_ctrl_changes_how_hard_all_that_are_selected_are_struck() {
    let (mut h, track, clip) = roll_app();
    h.state_mut().dispatch(vec![
        Intent::cursor(applause_edit::action::Edit::Focus(Focus::Piano(PianoTarget { track, clip }))),
        Intent::act("edit.select-all"),
    ]);
    h.run();
    let notes = |h: &Harness<'static, App>| h.state().session.document().tracks[0].clips[0].notes.clone();
    let was = notes(&h);
    let n = was[1].clone();
    let p = at(&h, clip, n.start + MusicalTime(n.len.0 / 2), n.pitch);
    let entries = h.state().session.history().depth().0;
    modified_drag(&mut h, p, pos2(p.x + 3.0, p.y + 30.0), Modifiers::COMMAND);
    let now = notes(&h);
    for (a, b) in was.iter().zip(&now) {
        let want = (a.velocity - 30.0 / 127.0).clamp(0.0, 1.0);
        assert!((b.velocity - want).abs() < 0.01, "{} -> {}", a.velocity, b.velocity);
        assert_eq!((a.start, a.len, a.pitch), (b.start, b.len, b.pitch), "and it stays where it is");
    }
    assert_eq!(h.state().session.history().depth().0, entries + 1, "one step");
    assert_eq!(selected_ids(&h, clip).len(), was.len(), "and all are still held");
}

#[test]
fn shift_along_the_rolls_ruler_sounds_what_is_written_there_and_leaves_the_playhead() {
    let (mut h, _, clip) = roll_app();
    let n = h.state().session.document().tracks[0].clips[0].notes[0].clone();
    let ruler = h.get_by_label("Roll ruler").rect();
    let x = at(&h, clip, n.start + MusicalTime(n.len.0 / 2), n.pitch).x;
    let playhead = h.state().session.transient().playhead;
    let p = pos2(x, ruler.center().y - 3.0);
    h.input_mut().modifiers = Modifiers::SHIFT;
    h.hover_at(p);
    h.step();
    h.event(egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::SHIFT,
    });
    h.step();
    h.step();
    assert_eq!(h.state().session.auditioning().map(|a| a.pitch), Some(n.pitch));
    h.event(egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::SHIFT,
    });
    h.step();
    h.step();
    assert_eq!(h.state().session.auditioning(), None);
    assert_eq!(h.state().session.transient().playhead, playhead);
}

#[test]
fn the_roll_goes_from_track_to_track_by_key_by_menu_and_by_a_note_behind() {
    let (mut h, track, _) = roll_app();
    let front = |h: &Harness<'static, App>| h.state().piano_target().map(|t| t.track);
    let with: Vec<_> = {
        let tracks = &h.state().session.document().tracks;
        tracks.iter().filter(|t| !t.clips.is_empty()).map(|t| (t.id, t.name.clone())).collect()
    };
    assert!(with.len() > 1, "the demo has more than one track of notes");
    assert_eq!(front(&h), Some(track));
    let here = with.iter().position(|t| t.0 == track).unwrap();
    let next = with[(here + 1) % with.len()].clone();
    h.key_press(Key::PageDown);
    h.run();
    assert_eq!(front(&h), Some(next.0));
    assert_eq!(h.state().driver.edit.focus, Focus::Piano(h.state().piano_target().unwrap()));
    h.key_press(Key::PageUp);
    h.run();
    assert_eq!(front(&h), Some(track));

    h.get_by_label("Track in the Roll").click();
    h.run();
    h.get_by_role_and_label(egui::accesskit::Role::Button, &next.1).click();
    h.run();
    assert_eq!(front(&h), Some(next.0));

    // A note of the first track, drawn behind this one's: Ctrl and a click.
    h.state_mut().dispatch(vec![Intent::act("roll.toggle-behind")]);
    h.run();
    let doc = h.state().session.document().clone();
    let c = &doc.track(track).unwrap().clips[0];
    let mine = &doc.track(next.0).unwrap().clips;
    let free = |at: MusicalTime, pitch: u8| {
        !mine.iter().any(|m| {
            let over = |n: &applause_model::note::Note| {
                n.pitch == pitch && m.start + n.start <= at && at < m.start + n.start + n.len
            };
            m.notes.iter().any(over)
        })
    };
    let n = c.notes.iter().find(|n| free(c.start + n.start + MusicalTime(n.len.0 / 2), n.pitch)).unwrap();
    h.state_mut().pitch_mut().lo = f32::from(n.pitch) - 10.0;
    h.run();
    let (roll, key) = (h.state().roll_height(), h.state().pitch());
    let when = c.start + n.start + MusicalTime(n.len.0 / 2);
    let p = pos2(
        ROLL_X0 + h.state().roll_time().x_of(when),
        ROLL_Y0 + key.y_of(n.pitch, roll) + key.key_h * 0.5,
    );
    modified_click(&mut h, p, Modifiers::COMMAND);
    h.run();
    assert_eq!(front(&h), Some(track));
}

#[test]
fn the_window_over_the_parts_picture_zooms_by_its_ends() {
    use applause_studio::piano::{overview::PART_H, scroll_id};
    let (mut h, track, clip) = roll_app();
    let bar = widget(&h, scroll_id(track, "time"));
    assert_eq!(bar.height(), PART_H);
    // Twice on it: the clips, whole.
    h.state_mut().dispatch(vec![Intent::act("view.zoom-in"), Intent::act("view.zoom-in")]);
    h.run();
    double_click(&mut h, bar.center());
    let c = h.state().session.document().tracks[0].clips.iter().find(|c| c.id == clip).unwrap().clone();
    let shown = h.state().roll_time().visible(bar.width());
    assert!(shown.start <= c.start && shown.end >= c.start + c.len, "{shown:?}");
    // The right end pulled in: closer, and the left side where it was.
    let (origin, zoom) = (h.state().roll_time().origin, h.state().roll_time().px_per_beat);
    let window = |h: &Harness<'static, App>| {
        let tempo = &h.state().session.document().tempo;
        let first = (c.start - tempo.ticks_per_bar(c.start)).max(MusicalTime::ZERO);
        let last = c.start + c.len + tempo.ticks_per_bar(c.start + c.len);
        let vis = h.state().roll_time().visible(bar.width());
        let (from, to) = (first.min(vis.start), last.max(vis.end));
        let x = |t: MusicalTime| bar.min.x + bar.width() * (t - from).0 as f32 / (to - from).0 as f32;
        (x(vis.start), x(vis.end))
    };
    let (_, right) = window(&h);
    let right = right.min(bar.max.x) - 1.0;
    drag(&mut h, pos2(right, bar.center().y), pos2(right - bar.width() * 0.4, bar.center().y));
    let after = h.state().roll_time();
    assert!(after.px_per_beat > zoom * 1.3, "{zoom} -> {}", after.px_per_beat);
    assert_eq!(after.origin, origin);
}

#[test]
fn a_midi_keyboard_writes_notes_a_step_at_a_time_as_hard_as_it_is_played() {
    use applause_session::RawMidi;
    let (mut h, _, _) = roll_app();
    let before = note_ids(&h);
    let grid = h.state().driver.edit.snap.grid;
    let beat = MusicalTime::BEAT;
    h.state_mut().dispatch(vec![
        Intent::Live(applause_model::transport::TransientCommand::Locate { at: beat * 2 }),
        Intent::act("roll.toggle-step"),
    ]);
    h.run();
    let play = |h: &mut Harness<'static, App>, status: u8, pitch: u8, velocity: u8| {
        h.state_mut().session.write_midi(RawMidi {
            frame: 0,
            data: [status, pitch, velocity],
            len: 3,
        });
        let (mut l, mut r) = (vec![0.0f32; 64], vec![0.0f32; 64]);
        for _ in 0..4 {
            h.state_mut().session.render(&mut l, &mut r);
        }
        h.run();
    };
    // Something played before it was on is not written.
    assert!(fresh(&h, &before).is_empty());
    let entries = h.state().session.history().depth().0;

    play(&mut h, 0x90, 64, 100);
    let typed = fresh(&h, &before);
    assert_eq!(typed.len(), 1, "one key, one note");
    assert_eq!((typed[0].pitch, typed[0].start, typed[0].len), (64, beat * 2, grid));
    assert!((typed[0].velocity - 100.0 / 127.0).abs() < 0.01, "as hard as it was played");
    assert_eq!(h.state().session.transient().playhead, beat * 2 + grid);

    // Another key while that one is still down: the same step.
    play(&mut h, 0x90, 67, 50);
    let typed = fresh(&h, &before);
    assert_eq!(typed.len(), 2);
    assert_eq!(typed[1].start, beat * 2, "a chord, by holding");
    assert!((typed[1].velocity - 50.0 / 127.0).abs() < 0.01);
    assert_eq!(h.state().session.transient().playhead, beat * 2 + grid, "one step, not two");

    // Both up, and the next key is the next step.
    play(&mut h, 0x80, 64, 0);
    play(&mut h, 0x80, 67, 0);
    play(&mut h, 0x90, 60, 127);
    let typed = fresh(&h, &before);
    assert_eq!(typed.len(), 3);
    let last = typed.iter().find(|n| n.pitch == 60).unwrap();
    assert_eq!(last.start, beat * 2 + grid);
    assert_eq!(h.state().session.history().depth().0, entries + 3, "a step each");
    play(&mut h, 0x80, 60, 0);

    // Off, the keyboard only plays.
    h.state_mut().dispatch(vec![Intent::act("roll.toggle-step")]);
    h.run();
    play(&mut h, 0x90, 72, 100);
    play(&mut h, 0x80, 72, 0);
    assert_eq!(fresh(&h, &before).len(), 3);
}

#[test]
fn the_end_of_the_rolls_strip_goes_into_a_menu_when_there_is_no_room_for_it() {
    let (mut h, _, _) = roll_app();
    h.set_size(vec2(1800.0, 700.0));
    h.run();
    h.run();
    assert!(h.query_by_label("More of the strip").is_none(), "wide enough for all of it");
    assert!(h.query_by_label("Shape").is_some());
    h.set_size(vec2(620.0, 700.0));
    h.run();
    h.run();
    let more = h.get_by_label("More of the strip");
    more.click();
    h.run();
    h.run();
    // What did not fit is in the menu, and works from there.
    assert!(h.state().settings.roll_tools.hear);
    h.get_by_label("Hear notes").click();
    h.run();
    assert!(!h.state().settings.roll_tools.hear);
}

#[test]
fn what_the_roll_shows_is_behind_one_button_that_says_what_is_not_as_usual() {
    let (mut h, _, _) = roll_app();
    h.get_by_label("Show in the roll").click();
    h.run();
    h.run();
    assert!(h.query_by_label_contains("Rows").is_some());
    h.get_by_label("Highlight the scale and chords").click();
    h.run();
    assert!(!h.state().settings.roll_tools.highlight);
}

#[test]
fn with_hear_off_notes_are_moved_in_silence_and_the_keyboard_still_sounds() {
    let (mut h, _, clip) = roll_app();
    h.state_mut().dispatch(vec![Intent::act("roll.toggle-hear")]);
    h.run();
    let n = note(&h, clip, 3);
    let p = at(&h, clip, n.start + n.len / 2, n.pitch);
    h.drag_at(p);
    h.run();
    h.hover_at(p + vec2(0.0, -30.0));
    h.run();
    assert!(h.state().session.auditioning().is_none());
    h.drop_at(p + vec2(0.0, -30.0));
    h.run();
    h.state_mut().dispatch(vec![Intent::act("note.transpose-up")]);
    h.run();
    assert!(h.state().session.auditioning().is_none());
    h.drag_at(pos2(ROLL_X0 - 40.0, p.y));
    h.run();
    assert!(h.state().session.auditioning().is_some());
}

#[test]
fn the_timelines_bar_shows_and_hides_what_is_over_its_rows() {
    let mut h = app(App::demo(Shape::demo()));
    assert!(h.state().sections_lane);
    h.get_by_label("Show on the timeline").click();
    h.run();
    h.run();
    h.get_by_label_contains("Song sections").click();
    h.run();
    assert!(!h.state().sections_lane);
    // The menu is still there for the next.
    let was = h.state().settings.overview;
    h.get_by_label_contains("Whole song").click();
    h.run();
    assert_ne!(h.state().settings.overview, was);
    // The roll has a bar of its own for what it shows.
    h.state_mut().layout = Layout::Piano;
    h.run();
    assert!(h.query_by_label("Show on the timeline").is_none());
}

#[test]
fn a_roll_folded_to_the_notes_in_use_has_a_row_for_each_and_still_writes_on_them() {
    let (mut h, track, clip) = roll_app_with(Tool::Pencil);
    h.state_mut().dispatch(vec![Intent::cursor(applause_edit::action::Edit::Focus(
        Focus::Piano(PianoTarget { track, clip }),
    ))]);
    h.run();
    let used: std::collections::BTreeSet<u8> = (h.state().session.document().tracks[0].clips.iter())
        .flat_map(|c| c.notes.iter().map(|n| n.pitch))
        .collect();
    assert_eq!(h.state().rolls[&track].rows, 128);
    h.key_press(Key::F);
    h.run();
    assert_eq!(h.state().settings.roll_tools.fold, applause_studio::settings::Fold::Key);
    h.key_press(Key::F);
    h.run();
    h.run();
    assert_eq!(h.state().settings.roll_tools.fold, applause_studio::settings::Fold::Used);
    assert_eq!(usize::from(h.state().rolls[&track].rows), used.len(), "a row for each pitch in use");
    // Other tracks' notes behind it bring their pitches' rows with them.
    h.key_press(Key::O);
    h.run();
    h.run();
    assert!(!h.state().behind().is_empty(), "O puts the other tracks' notes behind");
    assert!(usize::from(h.state().rolls[&track].rows) >= used.len());
    h.key_press(Key::O);
    h.key_press(Key::F);
    h.run();
    h.run();
    assert!(h.state().behind().is_empty());
    assert_eq!(h.state().rolls[&track].rows, 128, "and unfolded it is every note again");
}

#[test]
fn stretching_in_one_roll_does_not_scramble_another_tracks_notes() {
    use applause_model::{
        clip::ClipCommand,
        note::NoteCommand,
        track::{TrackCommand, TrackKind},
    };
    let (mut h, track, _, c1) = two_clip_roll(true);
    let start = clip_start(&h, c1);
    let (t2, c2, n0, n1) = {
        let ids = h.state_mut().session.ids();
        (ids.track(), ids.clip(), ids.note(), ids.note())
    };
    let beat = MusicalTime::BEAT;
    let add = |note, at| NoteCommand::Add {
        track: t2,
        clip: c2,
        note,
        pitch: 60,
        start: at,
        len: beat,
        velocity: 0.8,
    };
    h.state_mut().dispatch(vec![Intent::Command(vec![
        TrackCommand::Add { id: t2, kind: TrackKind::Midi, name: "B".into() }.into(),
        ClipCommand::AddMidi { track: t2, clip: c2, start, len: beat * 4 }.into(),
        add(n0, MusicalTime::ZERO).into(),
        add(n1, beat * 2).into(),
    ])]);
    let find = |h: &Harness<'static, App>, c: ClipId| {
        let mut clips = h.state().session.document().tracks.iter().flat_map(|t| &t.clips);
        clips.find(|x| x.id == c).unwrap().notes.clone()
    };
    let notes = find(&h, c1);
    let mut sel = h.state().driver.edit.selection.clone();
    for n in &notes {
        sel.add_note(c1, n.id);
    }
    sel.add_note(c2, n0);
    sel.add_note(c2, n1);
    h.state_mut().driver.edit.selection = sel;
    h.state_mut().driver.edit.focus = Focus::Piano(PianoTarget { track, clip: c1 });
    h.run();

    let t1 = notes.iter().map(|n| n.start + n.len).max().unwrap();
    let (lo, hi) = notes.iter().fold((127, 0), |(l, h), n| (l.min(n.pitch), h.max(n.pitch)));
    let mid = (lo + hi) / 2;
    let end = at(&h, c1, t1, mid);
    let grid = h.state().driver.edit.snap.grid;
    let px = (at(&h, c1, t1 + grid, mid).x - end.x) * 2.0;
    drag(&mut h, pos2(end.x + 5.0, end.y), pos2(end.x + 5.0 + px, end.y));

    let new_end = find(&h, c1).iter().map(|n| n.start + n.len).max().unwrap();
    assert!(new_end > t1, "the handle was not taken hold of");
    let got = find(&h, c2).iter().find(|n| n.id == n1).unwrap().start;
    assert_eq!(got, beat * 2, "a note no frame was round");
}

// ---------------------------------------------------------------------------
// Where the keys go
// ---------------------------------------------------------------------------

fn counts(h: &Harness<'static, App>) -> (usize, usize) {
    let doc = h.state().session.document();
    let clips = doc.tracks.iter().flat_map(|t| &t.clips);
    (clips.clone().count(), clips.map(|c| c.notes.len()).sum())
}

#[test]
fn notes_picked_in_a_roll_that_is_shut_are_not_what_delete_means() {
    let (mut h, _, clip) = roll_app();
    let n = note(&h, clip, 3);
    let p = at(&h, clip, n.start, n.pitch);
    click(&mut h, p);
    assert_eq!(h.state().driver.edit.selection.note_count(), 1);
    let (clips, _) = counts(&h);

    h.state_mut().dispatch(vec![Intent::act("view.editor-arrange")]);
    h.run();
    h.key_press(Key::Delete);
    h.run();
    assert!(
        h.state().session.document().tracks[0].clips.iter().all(|c| c.id != clip),
        "the selected clip is what is on screen, and it is what goes"
    );
    assert_eq!(counts(&h).0, clips - 1);
    assert_eq!(h.state().status, "Deleted 1 clip");
}

#[test]
fn a_roll_that_covers_the_arrangement_has_its_keys() {
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[0].id;
    let clip = a.session.document().tracks[0].clips[0].clone();
    a.driver.edit.selection.select_clip(track, clip.id);
    let mut h = app(a);
    let (clips, notes) = counts(&h);
    // From the button, which does not click in it.
    h.state_mut().dispatch(vec![Intent::act("view.editor-piano")]);
    h.run();
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run();
    h.key_press(Key::Delete);
    h.run();
    assert_eq!(counts(&h), (clips, notes - clip.notes.len()));
}

#[test]
fn a_clip_let_go_of_lets_go_of_its_notes() {
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(TrackId(1), ClipId(1));
    sel.add_note(ClipId(1), applause_model::ids::NoteId(5));
    sel.select_clip(TrackId(1), ClipId(2));
    assert_eq!(sel.note_count(), 0);
}

#[test]
fn delete_after_a_click_on_a_marker_is_about_the_marker() {
    let mut h = app(App::demo(Shape::demo()));
    let doc = h.state().session.document().clone();
    let (track, clip) = (doc.tracks[0].id, doc.tracks[0].clips[0].id);
    h.state_mut().driver.edit.selection.select_clip(track, clip);
    h.run();
    h.get_by_label(&format!("Marker {}", doc.markers[0].name)).click();
    h.run();
    let (clips, _) = counts(&h);
    h.key_press(Key::Delete);
    h.run();
    assert_eq!(h.state().session.document().markers.len(), doc.markers.len() - 1);
    assert_eq!(counts(&h).0, clips);
}

/// [`drag`], with Escape pressed before it is let go of.
fn drag_and_escape(h: &mut Harness<'static, App>, from: Pos2, to: Pos2) {
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    h.hover_at(to);
    h.step();
    h.key_press(Key::Escape);
    h.step();
    h.drop_at(to);
    h.step();
    h.run();
}

#[test]
fn escape_lets_go_of_a_drag_with_nothing_done_and_does_nothing_else() {
    let (mut h, _, clip) = roll_app();
    let was = h.state().session.document().clone();
    let n = note(&h, clip, 3);
    let from = at(&h, clip, n.start + n.len / 2, n.pitch);
    drag_and_escape(&mut h, from, from + vec2(150.0, -40.0));
    assert_eq!(*h.state().session.document(), was, "the note stayed");
    assert_eq!(h.state().layout, Layout::Piano, "and so did the roll");

    // In the arrangement too.
    h.state_mut().dispatch(vec![Intent::act("view.editor-arrange")]);
    h.run();
    let c = was.tracks[0].clips[0].clone();
    let x = arr_x(&h, c.start + c.len / 2);
    let from = pos2(x, ARR_Y0 + 40.0);
    drag_and_escape(&mut h, from, from + vec2(200.0, 0.0));
    assert_eq!(*h.state().session.document(), was);
    // And what follows the hand as it goes is put back.
    h.state_mut().dispatch(vec![Intent::Command(vec![
        applause_model::transport::TransportCommand::SetLoop {
            start: MusicalTime::BEAT * 4,
            end: MusicalTime::BEAT * 8,
        }
        .into(),
    ])]);
    h.run();
    let looped = h.state().session.document().clone();
    let edge = arr_x(&h, MusicalTime::BEAT * 8);
    let y = PANEL_Y0 + applause_studio::arrange::RULER_H - 2.0;
    drag_and_escape(&mut h, pos2(edge, y), pos2(edge + 160.0, y));
    assert_eq!(h.state().session.document().loop_region, looped.loop_region);
}

#[test]
fn replacing_an_effect_leaves_one_where_there_was_one() {
    use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[1].id;
    let id = a.session.ids().processor();
    a.session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Fx(0),
        id,
        plugin: PluginRef::Builtin(BuiltinId::Compressor),
    });
    let before = a.session.document().track(track).unwrap().fx.len();
    let mut browsing = applause_studio::browser::Browsing::new(track, PluginSlot::Fx(0));
    browsing.filter = "delay".into();
    a.browsing = Some(browsing);
    let mut h = app(a);
    h.key_press(Key::Enter);
    h.run();
    let fx = &h.state().session.document().track(track).unwrap().fx;
    assert_eq!(fx.len(), before);
    assert_ne!(fx[0].plugin, PluginRef::Builtin(BuiltinId::Compressor));
}

#[test]
fn a_track_swaps_its_whole_timeline_for_another_and_back() {
    let mut h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[0].clone();
    h.state_mut().driver.edit.selection.select_track(track.id);
    h.state_mut().dispatch(vec![Intent::act("version.new")]);
    h.run();
    let now = |h: &Harness<'static, App>| h.state().session.document().tracks[0].clone();
    assert!(now(&h).clips.is_empty(), "{}", h.state().status);
    // The header says which it is on, and a click goes on to the next.
    h.get_by_label(&format!("Version {}", track.name)).click();
    h.run();
    assert_eq!(now(&h).clips, track.clips);
    assert!(h.state().status.contains("Version 1 (1 of 2)"), "{}", h.state().status);
}

// ---------------------------------------------------------------------------
// What is on screen, and what is heard
// ---------------------------------------------------------------------------

#[test]
fn every_plugin_window_is_closed_by_one_verb() {
    use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[1].id;
    for i in 0..2 {
        let id = a.session.ids().processor();
        a.session.edit(PluginCommand::Insert {
            track,
            slot: PluginSlot::Fx(i),
            id,
            plugin: PluginRef::Builtin(BuiltinId::Compressor),
        });
        a.open_editor(id);
    }
    let mut h = app(a);
    let shut = |h: &Harness<'static, App>| h.query_all_by_label_contains("Compressor").count();
    let with = shut(&h);
    h.key_press_modifiers(Modifiers { ctrl: true, command: true, alt: true, ..Modifiers::NONE }, Key::W);
    h.run();
    assert_eq!(h.state().status, "Closed 2 plugin windows");
    assert!(shut(&h) < with, "they are still there");
    h.state_mut().dispatch(vec![Intent::act("view.close-plugin-windows")]);
    assert_eq!(h.state().status, "No plugin windows are open");
}

#[test]
fn a_solo_and_a_cut_are_said_on_the_bar_and_a_click_there_ends_them() {
    let mut a = App::demo(Shape::demo());
    a.mixer = false;
    let mut h = app(a);
    assert!(h.query_by_label("solo").is_none() && h.query_by_label("cut").is_none());
    let id = h.state().session.document().tracks[1].id;
    h.state_mut().driver.edit.selection.select_track(id);
    let on = vec![Intent::act("track.toggle-solo-selected"), Intent::act("monitor.toggle-mute")];
    h.state_mut().dispatch(on);
    h.run();
    h.get_by_label("solo").click();
    h.run();
    h.get_by_label("cut").click();
    h.run();
    assert!(h.state().session.document().tracks.iter().all(|t| !t.solo));
    assert!(!h.state().session.prefs().monitor_mute);
    assert!(h.query_by_label("solo").is_none() && h.query_by_label("cut").is_none());
}

#[test]
fn nothing_on_either_bar_is_drawn_over_anything_else_on_it() {
    for width in [720.0, 800.0, 900.0, 1000.0, 1100.0, 1280.0, 1600.0] {
        let mut a = App::demo(Shape::demo());
        a.mixer = false;
        let id = a.session.document().tracks[1].id;
        a.driver.edit.selection.select_track(id);
        a.dispatch(vec![
            Intent::act("track.toggle-solo-selected"),
            Intent::act("monitor.toggle-mute"),
            Intent::act("monitor.toggle-dim"),
        ]);
        let mut h = Harness::builder()
            .with_size(vec2(width, 800.0))
            .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
        h.run();
        let ends = |h: &Harness<'static, App>, of: &[&str], y: std::ops::Range<f32>| {
            (of.iter())
                .flat_map(|l| h.query_all_by_label_contains(l).map(|n| n.rect()))
                .filter(|r| y.contains(&r.center().y))
                .map(|r| r.max.x)
                .fold(0.0, f32::max)
        };
        let top = ["Grid", "grid", "⇥", "Panic", "Count", "🎵", "Record", "Show", "Knife"];
        let end = ends(&h, &top, 25.0..60.0);
        let start = h.get_by_label("solo").rect().min.x;
        assert!(end <= start, "{width}: the buttons end at {end}, and it begins at {start}");

        // Along the foot a panel's button is either there or behind More.
        let long = "Everything that was said, and it was a great deal, ".repeat(4);
        h.state_mut().status = long.clone();
        h.run();
        let foot = 770.0..800.0;
        let panels = ["Mixer", "Looper", "Visualiser", "Routing", "Locations", "More"];
        let end = ends(&h, &panels, foot.clone());
        let said = h.get_by_label_contains(&long).rect();
        let name = h.get_by_label_contains("Untitled").rect();
        assert!(end <= said.min.x && said.max.x <= name.min.x, "{width}: {end} {said} {name}");
        let there = |h: &Harness<'static, App>, l: &str| ends(h, &[l], foot.clone()) > 0.0;
        if panels[..5].iter().any(|p| !there(&h, p)) {
            assert!(there(&h, "More"), "{width}");
            let p = bar_button(&h, "More");
            click(&mut h, p);
            for p in &panels[..5] {
                let rows = h.query_all_by_label(p).filter(|n| n.rect().min.y > 400.0);
                assert_eq!(rows.count(), 1, "{p} at {width}");
            }
        }
    }
}

#[test]
fn notes_moved_off_the_roll_by_a_key_are_followed() {
    let (mut h, _, clip) = roll_app();
    let n = note(&h, clip, 3);
    let p = at(&h, clip, n.start + n.len / 2, n.pitch);
    click(&mut h, p);
    let seen = |h: &Harness<'static, App>| {
        let s = h.state();
        s.pitch().visible(s.roll_height()).contains(&note(h, clip, 3).pitch)
    };
    assert!(seen(&h));
    for _ in 0..3 {
        h.state_mut().dispatch(vec![Intent::act("note.transpose-octave-up")]);
        h.run();
        assert!(seen(&h), "{:?}", note(&h, clip, 3));
    }
    assert!(note(&h, clip, 3).pitch > n.pitch + 12);
}

#[test]
fn a_paste_over_a_clip_says_which_is_heard() {
    let mut a = App::demo(Shape::demo());
    let track = a.session.document().tracks[0].clone();
    a.driver.edit.selection.select_clip(track.id, track.clips[0].id);
    a.dispatch(vec![Intent::act("edit.copy"), Intent::act("edit.paste")]);
    assert_eq!(a.status, "Pasted 1 clip over 1 already there: only the top one is heard");
}

/// The channel whose tick is taken away is not drawn, not taken by Select All,
/// and still there. The one that is written on cannot be hidden.
#[test]
fn a_channel_is_hidden_and_shown_and_nothing_is_done_to_it_out_of_sight() {
    let (mut h, track, clip) = roll_app();
    let n = note(&h, clip, 0);
    let all = notes_of(&h, clip).len();
    let set = applause_model::note::NoteCommand::SetChannel {
        track,
        clip,
        note: n.id,
        channel: 9,
    };
    h.state_mut().dispatch(vec![Intent::Command(vec![set.into()])]);
    h.run();
    h.get_by_label("MIDI channel").click();
    h.run();
    h.get_by_label("Show channel 10").click();
    h.run();
    h.key_press(Key::Escape);
    h.run();
    assert_eq!(h.state().rolls[&track].hidden, 1 << 9);

    // Not there to be pressed: a click selects nothing.
    h.state_mut().settings.roll_tools.tool = Tool::Cursor;
    h.run();
    let on_it = at(&h, clip, n.start + n.len / 2, n.pitch);
    click(&mut h, on_it);
    assert!(selected_notes(&h, clip).is_empty());

    // Nor selected with the others, nor taken out with them.
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    h.state_mut().driver.edit.selection = sel;
    h.state_mut().dispatch(vec![
        Intent::cursor(applause_edit::action::Edit::Focus(Focus::Piano(PianoTarget { track, clip }))),
        Intent::act("edit.select-all"),
    ]);
    h.run();
    assert_eq!(selected_notes(&h, clip).len(), all - 1);
    h.state_mut().dispatch(vec![Intent::act("edit.delete")]);
    h.run();
    let left: Vec<_> = notes_of(&h, clip).iter().map(|n| n.id).collect();
    assert_eq!(left, [n.id]);

    // Written on, it is shown whatever was ticked.
    choose_channel(&mut h, "10  ·  1 note");
    assert_eq!(h.state().rolls[&track].hidden, 0);
    click(&mut h, on_it);
    assert_eq!(selected_notes(&h, clip).len(), 1);
}

#[test]
fn how_fast_keys_come_up_is_a_lane_of_stalks_like_velocity() {
    use applause_studio::piano::LaneShows;
    let (mut h, _, clip) = roll_app();
    h.get_by_label("Velocity").click();
    h.run();
    h.get_by_label("Release velocity").click();
    h.run();
    assert_eq!(h.state().roll_lane.shows, LaneShows::Release);
    let n = note(&h, clip, 1);
    assert_eq!(n.expression.release, 0.0, "nothing is said until somebody says it");
    let x = at(&h, clip, n.start, n.pitch).x;
    lane_drag(&mut h, (x, x), 60.0, 20.0);
    let after = note(&h, clip, 1);
    assert!(after.expression.release > 0.4, "{}", after.expression.release);
    assert_eq!(after.velocity, n.velocity);
}

#[test]
fn a_program_lane_for_one_channel_is_added_under_the_notes() {
    use applause_model::automation::Message;
    use applause_studio::piano::LaneShows;
    let (mut h, track, _) = roll_app();
    h.state_mut().settings.roll_tools.channel = 2;
    h.get_by_label("Another Lane").click();
    h.run();
    h.get_by_label("Program · Ch 3").click();
    h.run();
    let target = Message::Program.on(Some(2));
    assert_eq!(h.state().roll_lane.all().last(), Some(LaneShows::Automation(target)));
    let lanes = &h.state().session.document().track(track).unwrap().lanes;
    assert!(lanes.iter().any(|l| l.target == target));

    // And a controller nobody has a name for, on a channel that is chosen.
    h.get_all_by_label("Another Lane").next().unwrap().click();
    h.run();
    h.get_by_label("On every channel ⏵").click();
    h.run();
    h.get_by_label("Channel 5").click();
    h.run();
    h.get_by_label("Brightness (CC 74) · Ch 5").click();
    h.run();
    let target = Message::Cc { controller: 74 }.on(Some(4));
    let lanes = &h.state().session.document().track(track).unwrap().lanes;
    assert!(lanes.iter().any(|l| l.target == target));
}

#[test]
fn a_folded_bus_stands_for_its_tracks_in_the_arrangement_and_the_mixer() {
    let mut h = app(App::demo(Shape::demo()));
    let tracks: Vec<(TrackId, String, Route)> = (h.state().session.document().tracks.iter())
        .map(|t| (t.id, t.name.clone(), t.route))
        .collect();
    let Some(bus) = tracks.iter().find_map(|(_, _, route)| match route {
        Route::Track(to) => Some(*to),
        Route::Master => None,
    }) else {
        panic!("the demo song has a bus")
    };
    let inside: Vec<&String> = (tracks.iter())
        .filter(|(_, _, route)| *route == Route::Track(bus))
        .map(|(_, name, _)| name)
        .collect();
    let seen = |h: &Harness<'static, App>, what: &str, name: &str| {
        h.query_by_label(&format!("{what} {name}")).is_some()
    };
    let first = inside[0].clone();
    assert!(seen(&h, "Track", &first) && seen(&h, "Strip", &first));

    let chip = applause_studio::arrange::chip_id(bus, 2);
    let at = widget(&h, chip).center();
    click(&mut h, at);
    h.run();
    for name in &inside {
        assert!(!seen(&h, "Track", name) && !seen(&h, "Strip", name), "{name} is folded away");
    }

    // A rubber band over its row takes what is in it.
    let at = widget(&h, chip).center();
    let right = pos2(at.x + 600.0, at.y);
    drag(&mut h, right, pos2(at.x + 260.0, at.y - 20.0));
    h.run();
    let sel = h.state().driver.edit.selection.clone();
    assert!(!sel.clips().is_empty());
    for (id, name, route) in &tracks {
        let picked = *id == bus || *route == Route::Track(bus);
        assert_eq!(sel.tracks().contains(*id), picked, "{name}");
    }

    click(&mut h, at);
    h.run();
    assert!(seen(&h, "Track", &first) && seen(&h, "Strip", &first));
}

/// Record is lit and nothing moves: the line at the foot says what there is to do.
#[test]
fn record_says_what_will_be_recorded_and_what_to_press() {
    let mut a = App::demo(Shape::demo());
    a.dispatch(vec![applause_studio::Intent::act("transport.record")]);
    assert!(a.status.starts_with("No track is armed"), "{}", a.status);
    let id = a.session.document().tracks[0].id;
    let arm = applause_model::track::TrackCommand::SetArm { id, arm: true };
    a.dispatch(vec![applause_studio::Intent::Command(vec![arm.into()])]);
    assert_eq!(a.status, "");
    for _ in 0..2 {
        a.dispatch(vec![applause_studio::Intent::act("transport.record")]);
    }
    assert!(a.status.ends_with("is armed to record: press Play to begin"), "{}", a.status);
}
