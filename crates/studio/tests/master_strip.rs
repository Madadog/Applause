//! **The master channel's strip**: a rack like any other's, worked with the
//! mouse and the keys, and where its lanes are to be seen.

use applause_studio_shared as _;

use applause_model::automation::AutomationTarget;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{Track, TrackCommand, TrackKind};
use applause_model::Command;
use applause_studio::rack::slot_id;
use applause_studio::{App, Intent};
use egui::{pos2, Key, Modifiers, PointerButton, Pos2, Rect};
use egui_kittest::{kittest::Queryable, Harness};

const MASTER: TrackId = TrackId::MASTER;
const DRUMS: TrackId = TrackId(1);
/// A compressor on the drums, a gain on the master.
const GLUE: ProcessorId = ProcessorId(40);
const TRIM: ProcessorId = ProcessorId(50);

type App_ = Harness<'static, App>;

fn insert(track: TrackId, id: ProcessorId, plugin: BuiltinId) -> Command {
    PluginCommand::Insert {
        track,
        slot: PluginSlot::Fx(0),
        id,
        plugin: PluginRef::Builtin(plugin),
    }
    .into()
}

fn app(extra: impl IntoIterator<Item = Command>) -> App_ {
    let mut a = App::new();
    a.mixer = true;
    let mut cmds: Vec<Command> = Vec::new();
    for (n, name) in [(1, "drums"), (2, "bass")] {
        let (id, kind) = (TrackId(n), TrackKind::Audio);
        let name = name.into();
        cmds.push(TrackCommand::Add { id, kind, name }.into());
    }
    cmds.push(insert(DRUMS, GLUE, BuiltinId::Compressor));
    cmds.extend(extra);
    a.session.edit_all(cmds);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
    applause_studio::app::setup(&h.ctx);
    h.run();
    h
}

fn with_trim() -> App_ {
    app([insert(MASTER, TRIM, BuiltinId::Gain)])
}

fn master(h: &App_) -> &Track {
    &h.state().session.document().master.strip
}

fn on(h: &App_, track: TrackId) -> Vec<ProcessorId> {
    let track = h.state().session.document().track(track).unwrap();
    track.fx.iter().map(|p| p.id).collect()
}

fn slot(h: &App_, track: TrackId, n: usize) -> Rect {
    let row = h.ctx.read_response(slot_id(track, n));
    row.unwrap_or_else(|| panic!("no row {n} on {track}")).rect
}

fn button(h: &mut App_, at: Pos2, button: PointerButton, pressed: bool) {
    let modifiers = Modifiers::NONE;
    let pos = at;
    h.input_mut().events.push(egui::Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers,
    });
    h.step();
}

fn click_with(h: &mut App_, at: Pos2, which: PointerButton) {
    h.hover_at(at);
    h.step();
    button(h, at, which, true);
    button(h, at, which, false);
    h.run();
}

fn click(h: &mut App_, at: Pos2) {
    click_with(h, at, PointerButton::Primary);
}

fn drag(h: &mut App_, from: Pos2, to: Pos2) {
    h.hover_at(from);
    h.step();
    button(h, from, PointerButton::Primary, true);
    h.hover_at(to);
    h.step();
    button(h, to, PointerButton::Primary, false);
    h.run();
}

fn undo(h: &mut App_) {
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
}

fn named(h: &App_, label: &str) -> Pos2 {
    h.get_by_label(label).rect().center()
}

#[test]
fn a_new_song_has_the_slots_and_nothing_in_them() {
    let h = app([]);
    assert!(master(&h).fx.is_empty());
    // Three, as in every strip with nothing in it, the first to add to.
    let (ours, theirs) = (slot(&h, MASTER, 0), slot(&h, DRUMS, 0));
    assert_eq!(ours.y_range(), theirs.y_range(), "the boxes line up");
    assert_eq!(ours.width(), theirs.width());
}

#[test]
fn an_effect_is_put_in_its_empty_slot_and_undone() {
    let mut h = app([]);
    let at = slot(&h, MASTER, 0).center();
    click(&mut h, at);
    let asked = h.state().browsing.clone().expect("no picker opened");
    assert_eq!((asked.track, asked.slot), (MASTER, PluginSlot::Fx(0)));
    for c in "limiter".chars() {
        h.input_mut().events.push(egui::Event::Text(c.to_string()));
    }
    h.run();
    h.key_press(Key::Enter);
    h.run();
    let fx = &master(&h).fx;
    assert_eq!(fx.len(), 1, "{}", h.state().status);
    assert_eq!(fx[0].plugin, PluginRef::Builtin(BuiltinId::Limiter));
    undo(&mut h);
    assert!(master(&h).fx.is_empty());
}

#[test]
fn an_effect_is_dragged_from_a_track_to_it_and_back() {
    let mut h = with_trim();
    // Onto the row after the one that is there: the end of the chain.
    let (from, to) = (slot(&h, DRUMS, 0), slot(&h, MASTER, 1));
    drag(&mut h, from.center(), to.center());
    assert_eq!(on(&h, MASTER), [TRIM, GLUE]);
    assert!(on(&h, DRUMS).is_empty());
    assert_eq!(h.state().status, "Moved Compressor to Master");

    // Up the chain, within it.
    let (from, to) = (slot(&h, MASTER, 1), slot(&h, MASTER, 0));
    drag(&mut h, from.center(), pos2(to.center().x, to.min.y + 2.0));
    assert_eq!(on(&h, MASTER), [GLUE, TRIM]);

    // With Shift, a copy on the track.
    h.input_mut().modifiers = Modifiers::SHIFT;
    let (from, to) = (slot(&h, MASTER, 1), slot(&h, DRUMS, 0));
    drag(&mut h, from.center(), to.center());
    h.input_mut().modifiers = Modifiers::NONE;
    h.run();
    assert_eq!(on(&h, MASTER), [GLUE, TRIM]);
    assert_eq!(on(&h, DRUMS).len(), 1);

    for _ in 0..3 {
        undo(&mut h);
    }
    assert_eq!((on(&h, MASTER), on(&h, DRUMS)), (vec![TRIM], vec![GLUE]));
}

/// Each copy is a processor of its own. Two of one number are a graph the
/// engine refuses, and from then on nothing done to the project is heard:
/// arming, monitoring and recording among it.
#[test]
fn effects_copied_one_after_another_have_a_number_each() {
    let mut h = with_trim();
    h.input_mut().modifiers = Modifiers::SHIFT;
    for (track, n) in [(DRUMS, 0), (MASTER, 0), (DRUMS, 0)] {
        let (from, to) = (slot(&h, track, n), slot(&h, TrackId(2), 0));
        drag(&mut h, from.center(), pos2(to.center().x, to.min.y + 2.0));
        assert!(h.state().status.starts_with("Copied"), "{}", h.state().status);
    }
    h.input_mut().modifiers = Modifiers::NONE;
    h.run();
    let mut ids = on(&h, TrackId(2));
    assert_eq!(ids.len(), 3);
    ids.extend([GLUE, TRIM]);
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 5, "{:?}", on(&h, TrackId(2)));
    assert_eq!(h.state().session.last_error(), None);
    assert_eq!(h.state().capture_warning(), None);
}

/// A project the engine refuses says so, rather than going on playing what
/// was there before with nothing to show for it.
#[test]
fn a_project_the_engine_refuses_says_so() {
    let mut h = with_trim();
    h.state_mut().session.edit(insert(DRUMS, TRIM, BuiltinId::Gain));
    assert!(h.state().session.last_error().is_some());
    let said = h.state().capture_warning();
    assert!(said.is_some_and(|w| w.contains("undo")), "{said:?}");
    undo(&mut h);
    assert_eq!(h.state().capture_warning(), None);
}

#[test]
fn the_dot_bypasses_and_the_row_opens_the_window() {
    let mut h = with_trim();
    let row = slot(&h, MASTER, 0);
    click(&mut h, pos2(row.min.x + 6.0, row.center().y));
    assert!(master(&h).fx[0].bypass);
    assert!(h.state().editors.is_empty());
    click(&mut h, row.center());
    assert_eq!(h.state().editors, [TRIM], "{}", h.state().status);
    let sel = &h.state().driver.edit.selection;
    assert_eq!(sel.strip(), Some(MASTER), "the verbs are about it now");
    assert!(sel.tracks().is_empty(), "and no track is picked with it");
    // Its window says where it is.
    h.get_by_label_contains("Master · fx 1");
}

#[test]
fn the_menu_of_a_slot_works_on_it() {
    let mut h = with_trim();
    let row = slot(&h, MASTER, 0).center();
    click_with(&mut h, row, PointerButton::Secondary);
    let at = named(&h, "Duplicate");
    click(&mut h, at);
    assert_eq!(on(&h, MASTER).len(), 2, "{}", h.state().status);
    click_with(&mut h, row, PointerButton::Secondary);
    let at = named(&h, "Remove");
    click(&mut h, at);
    assert_eq!(on(&h, MASTER).len(), 1);
    assert_ne!(on(&h, MASTER), [TRIM], "the first went, not its copy");
}

/// Its name is what picks it, and a key that deletes tracks then does not.
#[test]
fn clicking_its_name_picks_it_and_not_a_track() {
    let mut h = with_trim();
    let at = named(&h, "Strip drums");
    click(&mut h, at);
    let at = named(&h, "Strip Master");
    click(&mut h, at);
    assert_eq!(h.state().driver.edit.selection.strip(), Some(MASTER));
    let before = h.state().session.document().clone();
    for key in [Key::Delete, Key::M, Key::S, Key::R] {
        h.key_press(key);
        h.run();
    }
    assert_eq!(h.state().session.document(), &before);

    // The verb with no pointer behind it, on what is picked.
    h.state_mut()
        .dispatch(vec![Intent::act("view.insert-plugin")]);
    h.run();
    let asked = h.state().browsing.clone().expect("no picker opened");
    assert_eq!((asked.track, asked.slot), (MASTER, PluginSlot::Fx(1)));
}

#[test]
fn an_effect_out_of_the_sidebar_goes_on_the_end_of_its_chain() {
    let mut h = with_trim();
    let what = applause_studio::sidebar::Dragged::Plugin {
        plugin: PluginRef::Builtin(BuiltinId::Limiter),
        kind: applause_session::PluginKind::Effect,
        name: "Limiter".into(),
    };
    let onto = applause_studio::sidebar::Onto::Track {
        track: MASTER,
        at: None,
    };
    h.state_mut().drop_in(what, onto);
    h.run();
    let fx = &master(&h).fx;
    assert_eq!(fx.len(), 2, "{}", h.state().status);
    assert_eq!(fx[1].plugin, PluginRef::Builtin(BuiltinId::Limiter));
}

/// The master's fader is every strip's: fine with Shift, back to rest on a
/// double-click, one undo a drag.
#[test]
fn its_fader_is_dragged_like_any_other() {
    let mut h = app([]);
    let fader = h.get_by_label("Fader Master").rect();
    let depth = h.state().session.history().depth().0;
    let (x, y) = (fader.center().x, fader.min.y + fader.height() * 0.2);
    drag(&mut h, pos2(x, y), pos2(x, y + 40.0));
    assert!(master(&h).gain_db < -5.0, "{}", master(&h).gain_db);
    assert_eq!(h.state().session.history().depth().0, depth + 1);
    undo(&mut h);
    assert_eq!(master(&h).gain_db, 0.0);
    click_with(&mut h, pos2(x, y), PointerButton::Secondary);
    h.get_by_label("Learn MIDI CC");
    assert!(h.query_by_label("Automate").is_none(), "it has no lanes");
}

/// Asked for from a knob, a lane shows under the tracks, in a row of the
/// master's own that folds.
#[test]
fn a_lane_of_its_effects_is_drawn_under_the_last_track() {
    let mut h = with_trim();
    assert!(h.query_by_label("Track Master").is_none());
    let target = AutomationTarget::PluginParam {
        processor: TRIM,
        param: 0,
    };
    h.state_mut()
        .dispatch(vec![Intent::Automate(MASTER, target)]);
    h.run();
    assert_eq!(master(&h).lanes.len(), 1, "{}", h.state().status);
    let head = h.get_by_label("Track Master").rect();
    let last = h.get_by_label("Track bass").rect();
    assert!(head.min.y >= last.max.y - 1.0, "{head:?} {last:?}");

    // A point drawn on it, with the mouse.
    let at = pos2(head.max.x + 200.0, head.max.y + 20.0);
    h.hover_at(at);
    h.step();
    for pressed in [true, false, true, false] {
        h.input_mut().events.push(egui::Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run();
    assert_eq!(master(&h).lanes[0].curve.points().len(), 1);

    let at = named(&h, "Automation Master");
    click(&mut h, at);
    assert!(!h.state().open.contains(&MASTER));
    let folded = h.get_by_label("Track Master").rect();
    assert_eq!(folded.min.y, head.min.y);
    let at = named(&h, "Automation Master");
    click(&mut h, at);
    assert!(h.state().open.contains(&MASTER));
    undo(&mut h);
    undo(&mut h);
    assert!(master(&h).lanes.is_empty());
    assert!(h.query_by_label("Track Master").is_none());
}

#[test]
fn its_own_fader_says_it_cannot_be_automated() {
    let mut h = with_trim();
    h.state_mut()
        .dispatch(vec![Intent::Automate(MASTER, AutomationTarget::TrackGain)]);
    h.run();
    assert!(master(&h).lanes.is_empty());
    assert!(
        h.state().status.contains("no lanes"),
        "{}",
        h.state().status
    );
}
