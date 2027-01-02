//! **The drum roll, from the outside**: that a track of drums opens as one,
//! what the pencil, the pointer and the right button do to it, and that a kit
//! on several tracks is one grid that can be worked across.

use applause_studio_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use applause_edit::action::{Edit, Value};
use applause_edit::{Focus, Selection};
use applause_model::clip::Clip;
use applause_model::ids::{ClipId, TrackId};
use applause_model::note::Note;
use applause_model::plugin::{BuiltinId, PluginInstance, PluginRef};
use applause_model::track::{Track, TrackCommand, TrackKind};
use applause_studio::settings::Tool;
use applause_studio::theme::Theme;
use applause_studio::{App, Intent};
use applause_time::MusicalTime;
use egui::{pos2, vec2, Event, Modifiers, PointerButton, Pos2};
use egui_kittest::{kittest::Queryable, Harness};

type H = Harness<'static, App>;

const STEP: MusicalTime = MusicalTime(MusicalTime::BEAT.0 / 4);

/// `(note, sixteenth)`: four kicks, a backbeat and eighths on the hat.
const BEAT: &[(u8, i64)] = &[
    (36, 0),
    (36, 6),
    (36, 10),
    (38, 4),
    (38, 12),
    (42, 0),
    (42, 2),
    (42, 4),
    (42, 8),
    (42, 12),
    (46, 14),
];

/// A song of one drum track, one clip of one bar and an empty second bar, with
/// that clip open in the split pane.
fn song() -> App {
    let mut app = App::new();
    app.mixer = false;
    app.view.px_per_beat = 96.0;
    let ids = app.session.ids();
    let (id, clip) = (ids.track(), ids.clip());
    let mut t = Track::new(id, TrackKind::Midi, "Drums".into());
    let machine = PluginRef::Builtin(BuiltinId::DrumMachine);
    t.instrument = Some(PluginInstance::new(ids.processor(), machine));
    let mut c = Clip::new(clip, MusicalTime(0), STEP * 16);
    for (pitch, at) in BEAT {
        let note = ids.note();
        c.notes
            .push(Note::plain(note, *pitch, STEP * *at, STEP, 0.8));
    }
    t.clips.push(c);
    // As somebody asked for it: a roll is a keyboard until they do.
    let map = applause_model::drums::MapRef::builtin("gm");
    t.drums = Some(Box::new(applause_model::drums::Drums::new(ids.kit(), map)));
    app.session.edit(TrackCommand::Insert {
        track: Box::new(t),
        index: 0,
    });
    app
}

fn open(mut app: App, size: egui::Vec2) -> H {
    show(&mut app, 0, "view.editor-split");
    let mut h = Harness::builder()
        .with_size(size)
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run();
    h
}

fn desk() -> H {
    open(song(), vec2(1280.0, 1000.0))
}

/// The same beat with each drum on a track of its own.
fn split() -> H {
    let mut app = song();
    let mut sel = Selection::new();
    sel.select_track(app.session.document().tracks[0].id);
    app.dispatch(vec![
        Intent::cursor(Edit::Selection(sel)),
        Intent::act("drums.split-each"),
    ]);
    let kick = (app.session.document().tracks.iter()).position(|t| t.name == "Kick");
    show(&mut app, kick.expect("split"), "view.editor-split");
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 1000.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run();
    h
}

fn show(app: &mut App, track: usize, verb: &str) {
    let t = &app.session.document().tracks[track];
    let mut sel = Selection::new();
    sel.select_clip(t.id, t.clips[0].id);
    app.dispatch(vec![
        Intent::cursor(Edit::Selection(sel)),
        Intent::act(verb.to_string()),
    ]);
}

/// The middle of a lane, a little into the sixteenth `step`.
fn at(h: &H, lane: &str, step: f32) -> Pos2 {
    let name = h.get_by_label(&format!("Lane {lane}")).rect();
    let ticks = MusicalTime((step * STEP.0 as f32) as i64);
    pos2(
        name.max.x + h.state().view.x_of(ticks) + 3.0,
        name.center().y,
    )
}

/// Every hit of the song: what, on which sixteenth.
fn beat(h: &H) -> Vec<(u8, i64)> {
    let doc = h.state().session.document();
    let clips = doc.tracks.iter().flat_map(|t| &t.clips);
    let mut out: Vec<_> = clips
        .flat_map(|c| (c.notes.iter()).map(|n| (n.pitch, (c.start + n.start).0 / STEP.0)))
        .collect();
    out.sort_unstable();
    out
}

fn with(more: &[(u8, i64)]) -> Vec<(u8, i64)> {
    let mut out = [BEAT, more].concat();
    out.sort_unstable();
    out
}

fn track(h: &H, name: &str) -> (TrackId, ClipId) {
    let doc = h.state().session.document();
    let t = doc.tracks.iter().find(|t| t.name == name).expect(name);
    (t.id, t.clips[0].id)
}

fn button(h: &mut H, pos: Pos2, button: PointerButton, pressed: bool, modifiers: Modifiers) {
    h.input_mut().modifiers = modifiers;
    h.input_mut().events.push(Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers,
    });
    h.step();
}

/// Press at the first point, go by way of the rest, and let go at the last.
fn stroke(h: &mut H, points: &[Pos2], which: PointerButton, mods: Modifiers) {
    h.hover_at(points[0]);
    h.step();
    button(h, points[0], which, true, mods);
    for p in &points[1..] {
        h.hover_at(*p);
        h.step();
    }
    button(h, points[points.len() - 1], which, false, mods);
    h.input_mut().modifiers = Modifiers::NONE;
    h.step();
    h.step();
}

fn click(h: &mut H, p: Pos2) {
    stroke(h, &[p], PointerButton::Primary, Modifiers::NONE);
}

fn undo(h: &mut H) {
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
}

#[test]
fn a_drum_track_opens_as_named_lanes_and_can_be_a_keyboard_instead() {
    let mut h = desk();
    h.get_by_label("Lane Kick");
    h.get_by_label("Lane Closed Hat");
    assert!(h.query_by_label("Lane E7").is_none(), "only the kit's own");

    h.get_by_label("Keys").click();
    h.run();
    assert!(h.query_by_label("Lane Kick").is_none());
    // And back, from the piano roll's own button.
    h.get_all_by_label("Drums").last().unwrap().click();
    h.run();
    h.get_by_label("Lane Kick");
}

#[test]
fn a_note_the_map_has_no_drum_for_has_a_lane_all_the_same() {
    let mut app = song();
    let (track, clip) = {
        let t = &app.session.document().tracks[0];
        (t.id, t.clips[0].id)
    };
    let note = app.session.ids().note();
    app.session.edit(applause_model::note::NoteCommand::Add {
        track,
        clip,
        note,
        pitch: 100,
        start: STEP,
        len: STEP,
        velocity: 0.5,
    });
    let mut h = open(app, vec2(1280.0, 1000.0));
    // It is below everything the map names, so bring it up.
    h.get_by_label("Used").click();
    h.run();
    h.get_by_label("Lane E7");
    h.get_by_label("Lane Kick");
    assert!(h.query_by_label("Lane Clap").is_none(), "nothing on it");
}

#[test]
fn a_click_fills_a_step_and_a_click_on_a_full_one_empties_it() {
    let mut h = desk();
    let p = at(&h, "Snare", 9.0);
    click(&mut h, p);
    assert_eq!(beat(&h), with(&[(38, 9)]));
    h.run();
    click(&mut h, p);
    assert_eq!(beat(&h), with(&[]));
    // Anywhere in the step, not only on the block: 15 of its 24 points along.
    let p = at(&h, "Snare", 4.6);
    click(&mut h, p);
    let without: Vec<_> = with(&[]).into_iter().filter(|n| *n != (38, 4)).collect();
    assert_eq!(beat(&h), without);
    undo(&mut h);
    assert_eq!(beat(&h), with(&[]));
}

#[test]
fn a_drag_fills_the_steps_of_one_lane_and_is_one_undo_step() {
    let mut h = desk();
    // Off the lane on the way, which changes nothing: it is the one pressed.
    let (from, over, to) = (
        at(&h, "Clap", 2.0),
        at(&h, "Closed Hat", 4.0),
        at(&h, "Clap", 6.0),
    );
    stroke(
        &mut h,
        &[from, over, to],
        PointerButton::Primary,
        Modifiers::NONE,
    );
    let claps: Vec<_> = (2..=6).map(|i| (39, i)).collect();
    assert_eq!(beat(&h), with(&claps));
    undo(&mut h);
    assert_eq!(beat(&h), with(&[]));
}

#[test]
fn the_repeat_tool_follows_the_pointer_from_lane_to_lane() {
    let mut h = desk();
    h.state_mut().settings.roll_tools.tool = Tool::Repeat;
    let (from, to) = (at(&h, "Closed Hat", 5.0), at(&h, "High Tom", 7.0));
    let corner = pos2(to.x, from.y);
    stroke(
        &mut h,
        &[from, corner, to],
        PointerButton::Primary,
        Modifiers::NONE,
    );
    let now = beat(&h);
    for hit in [(42, 5), (42, 6), (42, 7), (44, 7), (46, 7), (50, 7)] {
        assert!(now.contains(&hit), "{hit:?} in {now:?}");
    }
}

#[test]
fn the_right_button_erases_what_it_is_dragged_over() {
    let mut h = desk();
    let (from, to) = (at(&h, "Closed Hat", -0.1), at(&h, "Closed Hat", 5.0));
    let from = pos2(from.x.max(to.x - 120.0), from.y);
    stroke(
        &mut h,
        &[from, to],
        PointerButton::Secondary,
        Modifiers::NONE,
    );
    let hats: Vec<_> = beat(&h).into_iter().filter(|n| n.0 == 42).collect();
    assert_eq!(hats, [(42, 8), (42, 12)]);
    undo(&mut h);
    assert_eq!(beat(&h), with(&[]), "one step");
}

#[test]
fn a_hit_is_carried_to_another_drum_and_a_copy_with_shift() {
    let mut h = desk();
    let (from, to) = (at(&h, "Snare", 4.0), at(&h, "Clap", 5.0));
    stroke(&mut h, &[from, to], PointerButton::Primary, Modifiers::NONE);
    let mut want = with(&[(39, 5)]);
    want.retain(|n| *n != (38, 4));
    assert_eq!(beat(&h), want);
    undo(&mut h);
    stroke(
        &mut h,
        &[from, to],
        PointerButton::Primary,
        Modifiers::SHIFT,
    );
    assert_eq!(beat(&h), with(&[(39, 5)]));
}

#[test]
fn a_kit_on_several_tracks_is_one_grid_and_a_hit_goes_to_its_own_track() {
    let mut h = split();
    for lane in ["Kick", "Snare", "Closed Hat", "Open Hat"] {
        h.get_by_label(&format!("Lane {lane}"));
    }
    // Drawn on the snare's lane, with the kick's clip the one that was opened.
    let p = at(&h, "Snare", 9.0);
    click(&mut h, p);
    assert_eq!(beat(&h), with(&[(38, 9)]));
    let (snare, clip) = track(&h, "Snare");
    let focus = h.state().driver.edit.focus.piano().unwrap();
    assert_eq!((focus.track, focus.clip), (snare, clip));
    undo(&mut h);

    // And carried from one track to the other.
    let (from, to) = (at(&h, "Kick", 6.0), at(&h, "Snare", 7.0));
    stroke(&mut h, &[from, to], PointerButton::Primary, Modifiers::NONE);
    let mut want = with(&[(38, 7)]);
    want.retain(|n| *n != (36, 6));
    assert_eq!(beat(&h), want);
    undo(&mut h);
    assert_eq!(beat(&h), with(&[]));
}

#[test]
fn a_rubber_band_takes_hits_from_several_tracks() {
    let mut h = split();
    h.state_mut().settings.roll_tools.tool = Tool::Cursor;
    let (a, b) = (at(&h, "Kick", 3.5), at(&h, "Closed Hat", 4.9));
    let a = pos2(a.x, a.y - 4.0);
    stroke(&mut h, &[a, b], PointerButton::Primary, Modifiers::NONE);
    let sel = &h.state().driver.edit.selection;
    assert_eq!(sel.note_count(), 2, "a snare and a hat");
    for name in ["Snare", "Hats"] {
        let (_, clip) = track(&h, name);
        assert_eq!(sel.notes(clip).map(|n| n.len()), Some(1), "{name}");
    }
}

#[test]
fn a_hit_where_its_track_has_no_clip_starts_one_beside_the_others() {
    let mut h = split();
    // The snare loses its clip; the rest of the kit still has that bar.
    let (snare, clip) = track(&h, "Snare");
    h.state_mut()
        .session
        .edit(applause_model::clip::ClipCommand::Remove { track: snare, clip });
    h.run();
    let p = at(&h, "Snare", 4.0);
    click(&mut h, p);
    let doc = h.state().session.document();
    let t = doc.track(snare).unwrap();
    assert_eq!(t.clips.len(), 1);
    assert_eq!(
        (t.clips[0].start, t.clips[0].len),
        (MusicalTime(0), STEP * 16)
    );
    assert_eq!(t.clips[0].notes.len(), 1);
}

#[test]
fn a_lanes_name_sounds_it_and_its_menu_is_about_it() {
    let mut h = desk();
    let p = h.get_by_label("Lane Kick").rect().center();
    stroke(&mut h, &[p], PointerButton::Secondary, Modifiers::NONE);
    h.run_steps(3);
    h.get_by_label("Move to Own Track").click();
    h.run();
    let names: Vec<_> = (h.state().session.document().tracks.iter())
        .map(|t| t.name.clone())
        .collect();
    assert!(names.contains(&"Kick".to_string()), "{names:?}");
    assert_eq!(beat(&h), with(&[]), "and the beat is what it was");

    // The same grid, still.
    let p = h.get_by_label("Lane Snare").rect().center();
    stroke(&mut h, &[p], PointerButton::Secondary, Modifiers::NONE);
    h.run_steps(3);
    h.get_by_label("Select Its Hits").click();
    h.run();
    assert_eq!(h.state().driver.edit.selection.note_count(), 2);
}

#[test]
fn a_lane_is_muted_and_heard_alone_from_its_name() {
    let mut h = desk();
    let (id, _) = track(&h, &h.state().session.document().tracks[0].name.clone());
    let hushed = |h: &H| h.state().session.document().track(id).unwrap().hushed.clone();
    let press = |h: &mut H, what: &str| {
        let p = h.get_by_label(&format!("Lane {}", what.split(' ').nth(1).unwrap())).rect().center();
        h.hover_at(p);
        h.run_steps(3);
        h.get_by_label(what).click();
        h.run_steps(3);
    };
    press(&mut h, "Mute Kick");
    assert_eq!(hushed(&h), [36].into());
    press(&mut h, "Solo Snare");
    assert_eq!(hushed(&h).len(), 127);
    assert!(!hushed(&h).contains(&38));
    // Another beside it, and then all of them.
    press(&mut h, "Mute Kick");
    assert_eq!(hushed(&h).len(), 126);
    press(&mut h, "Mute Kick");
    press(&mut h, "Solo Snare");
    assert!(hushed(&h).is_empty());
    undo(&mut h);
    assert_eq!(hushed(&h).len(), 127);
}

#[test]
fn the_velocities_are_those_of_the_lane_that_was_pressed() {
    let mut h = desk();
    let lane = |h: &H| {
        let state = h.state();
        let t = &state.session.document().tracks[0];
        (state.rolls[&t.id].drums.lane).map(|(_, note)| note)
    };
    assert_eq!(lane(&h), None);
    let p = h.get_by_label("Lane Snare").rect().center();
    click(&mut h, p);
    assert_eq!(lane(&h), Some(38));
    // Again for every lane's.
    h.run();
    h.run();
    click(&mut h, p);
    assert_eq!(lane(&h), None);
}

#[test]
fn the_tracks_of_a_kit_say_so_and_one_click_selects_them_all() {
    let mut h = split();
    assert!(h.query_by_label("Kit of Drums").is_none(), "the bus is not");
    h.get_by_label("Kit of Kick").click();
    h.run();
    let kit = h.state().driver.edit.selection.tracks().len();
    assert_eq!(kit, 3, "kick, snare and hats");
    assert_eq!(h.state().driver.edit.focus, Focus::Arrange);
}

#[test]
fn notes_of_drums_open_on_the_timeline_are_the_grid_with_its_names() {
    let mut app = song();
    let mut sel = Selection::new();
    let (t, c) = {
        let t = &app.session.document().tracks[0];
        (t.id, t.clips[0].id)
    };
    sel.select_clip(t, c);
    app.dispatch(vec![
        Intent::cursor(Edit::Selection(sel)),
        Intent::act("view.toggle-inline"),
    ]);
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run();
    // Under the clips' ruler, so the grid begins where the names end.
    let name = h.get_by_label("Lane Kick").rect();
    let p = pos2(name.max.x + 3.0, name.center().y);
    click(&mut h, p);
    let mut want = with(&[]);
    want.retain(|n| *n != (36, 0));
    assert_eq!(beat(&h), want);
}

#[test]
fn how_long_a_hit_is_can_be_seen_and_dragged_when_asked_for() {
    let mut h = desk();
    let lens = |h: &H| -> Vec<i64> {
        let notes = &h.state().session.document().tracks[0].clips[0].notes;
        (notes.iter().filter(|n| n.pitch == 46))
            .map(|n| n.len.0 / STEP.0)
            .collect()
    };
    assert_eq!(lens(&h), [1]);
    h.get_by_label("Lengths").click();
    h.run();
    // The end of it, two points in, and half a step further on than that.
    let end = at(&h, "Open Hat", 15.0) - vec2(5.0, 0.0);
    let to = end + vec2(24.0, 0.0);
    stroke(&mut h, &[end, to], PointerButton::Primary, Modifiers::NONE);
    assert_eq!(lens(&h), [2]);
    assert_eq!(beat(&h), with(&[]), "and nothing moved");
}

#[test]
fn the_drum_verbs_open_from_the_track_menu() {
    let mut h = desk();
    h.get_by_label("Track").click();
    h.run_steps(3);
    assert!(h.query_by_label("Merge Drum Tracks").is_none());
    h.get_all_by_label_contains("Drums").last().unwrap().click();
    h.run_steps(4);
    h.get_by_label_contains("Split Drums to Tracks, One per Family")
        .click();
    h.run();
    assert!(h.state().session.document().tracks.len() > 3);
}

#[test]
fn a_map_is_chosen_from_the_rolls_own_menu_by_name() {
    let mut h = desk();
    h.state_mut().dispatch(vec![Intent::act_with(
        "drums.set-map",
        Value::Text("gs".into()),
    )]);
    h.run();
    h.get_by_label("Kit ▾").click();
    h.run_steps(4);
    h.get_by_label_contains("Split, One Track per Drum").click();
    h.run();
    assert!(h.state().session.document().tracks.len() > 3);
    assert_eq!(beat(&h), with(&[]));
}

/// Ten minutes of sixteenths at 120, on `tracks` tracks of one kit: all of it
/// in view, or at a zoom to work at.
fn long(tracks: usize, whole: bool) -> App {
    let mut app = App::new();
    app.mixer = false;
    app.view.px_per_beat = 32.0;
    let notes = [
        36, 38, 42, 46, 41, 43, 45, 47, 48, 50, 49, 51, 39, 37, 56, 54,
    ];
    let mut made = Vec::new();
    for k in 0..tracks {
        let ids = app.session.ids();
        let (id, clip) = (ids.track(), ids.clip());
        let mut t = Track::new(id, TrackKind::Midi, format!("Kit {k}"));
        let machine = PluginRef::Builtin(BuiltinId::DrumMachine);
        t.instrument = Some(PluginInstance::new(ids.processor(), machine));
        let mut c = Clip::new(clip, MusicalTime(0), STEP * 4800);
        for i in 0..4800i64 {
            // Four hits a step, on whichever tracks have them.
            for j in 0..4usize {
                let which = (i as usize * 3 + j * 5) % notes.len();
                if which % tracks == k {
                    let n = Note::plain(ids.note(), notes[which], STEP * i, STEP, 0.7);
                    c.notes.push(n);
                }
            }
        }
        t.clips.push(c);
        made.push(id);
        app.session.edit(TrackCommand::Insert {
            track: Box::new(t),
            index: k,
        });
    }
    let mut sel = Selection::new();
    made.iter().for_each(|id| sel.add_track(*id));
    app.dispatch(vec![Intent::cursor(Edit::Selection(sel))]);
    app.dispatch(vec![Intent::act(match tracks {
        1 => "drums.toggle-roll",
        _ => "drums.group",
    })]);
    if !whole {
        app.roll_view.px_per_beat = 96.0;
    }
    show(&mut app, 0, "view.editor-piano");
    app
}

fn shapes(h: &H) -> usize {
    fn count(s: &egui::Shape) -> usize {
        match s {
            egui::Shape::Vec(v) => v.iter().map(count).sum(),
            egui::Shape::Noop => 0,
            _ => 1,
        }
    }
    h.output().shapes.iter().map(|s| count(&s.shape)).sum()
}

/// The middling frame of forty, in milliseconds, and its shapes.
fn frame(app: App) -> (f64, usize) {
    let mut h = Harness::builder()
        .with_size(vec2(1440.0, 900.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run_steps(5);
    let mut took: Vec<f64> = (0..40)
        .map(|_| {
            let from = clock::now();
            h.step();
            from.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    took.sort_by(f64::total_cmp);
    (took[20], shapes(&h))
}

#[test]
fn ten_minutes_of_drums_cost_no_more_shapes_than_on_a_keyboard_however_many_tracks() {
    for whole in [false, true] {
        let drums = frame(long(1, whole));
        let mut app = long(1, whole);
        app.dispatch(vec![Intent::act("drums.toggle-roll")]);
        let keys = frame(app);
        let many = frame(long(16, whole));
        println!("19200 hits, whole {whole}: drums {drums:?}, keys {keys:?}, 16 tracks {many:?}");
        assert!(drums.1 < keys.1, "a mesh, not a shape a hit");
        assert!(many.1 < drums.1 + 500, "{many:?} against {drums:?}");
        // Several times what a debug build takes, for a machine that is busy.
        assert!(drums.0 < 60.0 && many.0 < 60.0, "{drums:?} {many:?}");
    }
}

#[test]
fn a_kit_of_three_tracks_in_the_split_pane() {
    let mut app = song();
    app.settings.theme = Theme::Dark;
    let mut sel = Selection::new();
    sel.select_track(app.session.document().tracks[0].id);
    app.dispatch(vec![
        Intent::cursor(Edit::Selection(sel)),
        Intent::act("drums.split-each"),
    ]);
    show(&mut app, 1, "view.editor-split");
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    applause_studio::app::setup(&h.ctx);
    h.run();
    h.snapshot("drum-roll-split");
}
