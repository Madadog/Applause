//! **The two grids, used by hand**: things people do about a grid, with the keys
//! and the mouse, and how many presses and drags each of them takes.

use applause_studio_shared as _;

use applause_edit::focus::Focus;
use applause_edit::GridOf;
use applause_model::ids::{ClipId, TrackId};
use applause_model::note::Note;
use applause_studio::app::Layout;
use applause_studio::fixture::Shape;
use applause_studio::settings::Tool;
use applause_studio::{App, Intent};
use applause_time::MusicalTime;
use egui::{pos2, vec2, Key, Modifiers, Pos2, Vec2};
use egui_kittest::{kittest::Queryable, Harness};

/// The top left of the roll's notes with the roll alone in the window, and of
/// the arrangement's rows: what `interaction.rs` has, and proves.
const X0: f32 = 184.0 + applause_studio::sidebar_tabs::RAIL_W;
const TOP: f32 = 61.0;
const ROLL_Y0: f32 = TOP
    + applause_studio::piano::STRIP_H
    + applause_studio::piano::RULER_H
    + applause_studio::chord_lane::CHORDS_H;
const ROWS_Y0: f32 = TOP + applause_studio::arrange::top_h(true, true, true);

const FULL: Vec2 = vec2(1280.0, 800.0);

/// Somebody at the keyboard and the mouse, and how much they have done: a key,
/// a click and a drag are one thing each, whatever is held with them.
struct Hand {
    h: Harness<'static, App>,
    did: usize,
}

impl Hand {
    fn at(a: App, size: Vec2) -> Self {
        let mut h = Harness::builder()
            .with_size(size)
            .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
        h.run();
        Self { h, did: 0 }
    }

    fn key(&mut self, mods: Modifiers, key: Key) {
        self.did += 1;
        self.h.key_press_modifiers(mods, key);
        self.h.run();
    }

    fn click(&mut self, at: Pos2) {
        self.did += 1;
        self.h.hover_at(at);
        self.h.step();
        self.h.drag_at(at);
        self.h.step();
        self.h.drop_at(at);
        self.h.run();
    }

    fn click_on(&mut self, label: &str) {
        let at = self.h.get_by_label(label).rect().center();
        self.click(at);
    }

    /// Press at `from` and carry it to `to`, with `mods` held all the while.
    fn hold(&mut self, from: Pos2, to: Pos2, mods: Modifiers) {
        self.did += 1;
        self.h.input_mut().modifiers = mods;
        self.h.hover_at(from);
        self.h.step();
        self.h.drag_at(from);
        self.h.step();
        self.h.hover_at(to);
        self.h.step();
        self.h.step();
    }

    fn let_go(&mut self, at: Pos2) {
        self.h.drop_at(at);
        self.h.step();
        self.h.input_mut().modifiers = Modifiers::NONE;
        self.h.run();
    }

    fn drag(&mut self, from: Pos2, to: Pos2, mods: Modifiers) {
        self.hold(from, to, mods);
        self.let_go(to);
    }

    fn says(&self, label: &str) -> bool {
        self.h.query_all_by_label(label).next().is_some()
    }

    /// Let this many seconds go by.
    fn wait(&mut self, seconds: f32) {
        for _ in 0..(seconds * 60.0) as usize {
            self.h.step();
        }
    }

    fn app(&self) -> &App {
        self.h.state()
    }

    fn size(&self, of: GridOf) -> String {
        self.app().driver.edit.grid(of).label()
    }

    fn notes(&self, clip: ClipId) -> Vec<Note> {
        let doc = self.app().session.document();
        let mut clips = doc.tracks.iter().flat_map(|t| t.clips.iter());
        let clip = clips.find(|c| c.id == clip).expect("the clip is there");
        clip.notes.to_vec()
    }

    /// Where a time in the song and a pitch are, with the roll alone.
    fn note_at(&self, at: MusicalTime, pitch: u8) -> Pos2 {
        let a = self.app();
        let y = a.pitch().y_of(pitch, a.roll_height()) + a.pitch().key_h * 0.5;
        pos2(X0 + a.roll_time().x_of(at), ROLL_Y0 + y)
    }

    /// Where a time is in a row of the arrangement.
    fn row_at(&self, at: MusicalTime, row: usize) -> Pos2 {
        let v = &self.app().view;
        pos2(X0 + v.x_of(at), ROWS_Y0 + v.row_h * (row as f32 + 0.5))
    }
}

fn ticks(t: i64) -> MusicalTime {
    MusicalTime(t)
}

fn open(tool: Tool, layout: Layout) -> (App, TrackId, ClipId) {
    let mut a = App::demo(Shape::demo());
    let t = &a.session.document().tracks[0];
    let (track, clip) = (t.id, t.clips[0].id);
    a.driver.edit.selection.select_clip(track, clip);
    a.settings.roll_tools.tool = tool;
    a.layout = layout;
    a.mixer = false;
    a.view.px_per_beat = 100.0;
    a.view.row_h = 64.0;
    a.roll_view.px_per_beat = 150.0;
    (a, track, clip)
}

/// The roll alone, with the pencil.
fn roll() -> (Hand, ClipId) {
    let (a, _, clip) = open(Tool::Pencil, Layout::Piano);
    (Hand::at(a, FULL), clip)
}

fn arrange() -> (Hand, ClipId) {
    let (a, _, clip) = open(Tool::Pencil, Layout::Arrange);
    (Hand::at(a, FULL), clip)
}

/// A row of the roll that nothing is written on, on screen.
fn empty_row(hand: &Hand, clip: ClipId) -> u8 {
    let notes = hand.notes(clip);
    let shown = hand.app().pitch().shown(hand.app().roll_height());
    let mut free = shown.filter(|p| notes.iter().all(|n| n.pitch.abs_diff(*p) > 1));
    free.nth(3).expect("an empty row")
}

const SHIFT: Modifiers = Modifiers::SHIFT;
const ALT: Modifiers = Modifiers::ALT;
const CTRL: Modifiers = Modifiers::COMMAND;
const NONE: Modifiers = Modifiers::NONE;

// -- ten things to do -----------------------------------------------------

#[test]
fn a_run_of_fast_triplets_is_drawn_and_one_of_them_let_off_the_grid() {
    let (mut hand, clip) = roll();
    let pitch = empty_row(&hand, clip);
    hand.key(NONE, Key::G);
    hand.key(NONE, Key::T);
    assert_eq!(hand.size(GridOf::Notes), "1/32t");
    let choosing = hand.did;
    for i in 0..3 {
        let at = hand.note_at(ticks(160 * i + 60), pitch);
        hand.click(at);
    }
    let run = |hand: &Hand| -> Vec<(i64, i64)> {
        let notes = hand.notes(clip);
        let mine = notes.iter().filter(|n| n.pitch == pitch);
        mine.map(|n| (n.start.0, n.len.0)).collect()
    };
    assert_eq!(run(&hand), [(0, 160), (160, 160), (320, 160)]);

    hand.did = 0;
    hand.key(NONE, Key::T);
    hand.key(SHIFT, Key::G);
    assert_eq!(hand.size(GridOf::Notes), "1/16");
    let from = hand.note_at(ticks(400), pitch);
    hand.drag(from, from + vec2(9.0, 0.0), ALT);
    let last = run(&hand)[2].0;
    assert!(
        last > 400 && last % 40 != 0,
        "it is where it was put, at {last}"
    );
    assert_eq!((choosing, hand.did), (2, 3));
    assert_eq!(
        hand.size(GridOf::Timeline),
        "1/16",
        "the clips' grid is as it was"
    );
}

#[test]
fn somebody_who_has_forgotten_which_g_it_is_finds_it_with_the_first() {
    let (mut hand, _) = roll();
    assert!(!hand.says("Off"));
    hand.key(NONE, Key::G);
    assert!(
        hand.says("Off"),
        "the panel has come up, with the key beside it"
    );
    hand.key(CTRL, Key::G);
    assert!(!hand.app().driver.edit.notes.on);
    assert!(
        hand.app().driver.edit.snap.on,
        "the timeline's is not touched"
    );
    assert_eq!(hand.did, 2);
}

#[test]
fn notes_are_rounded_to_eighths_in_the_middle_of_drawing_sixteenths() {
    let (mut hand, clip) = roll();
    hand.h
        .state_mut()
        .dispatch(vec![Intent::act("edit.select-all")]);
    hand.h.run();
    hand.key(SHIFT, Key::G);
    hand.key(NONE, Key::Q);
    assert!(hand.notes(clip).iter().all(|n| n.start.0 % 960 == 0));
    hand.key(NONE, Key::G);
    assert_eq!(hand.size(GridOf::Notes), "1/16");
    assert_eq!(hand.did, 3);
}

#[test]
fn clips_go_by_bars_while_notes_go_by_sixteenths() {
    let (a, _, clip) = open(Tool::Pencil, Layout::Arrange);
    let mut hand = Hand::at(a, FULL);
    hand.click_on("Timeline grid: 1/16");
    hand.click_on("1 bar");
    assert_eq!(hand.did, 2);
    assert_eq!(hand.size(GridOf::Timeline), "1 bar");
    assert_eq!(hand.size(GridOf::Notes), "1/16");
    let from = hand.row_at(ticks(1920), 0);
    hand.drag(from, from + vec2(370.0, 0.0), NONE);
    let doc = hand.app().session.document();
    let start = doc.tracks[0]
        .clips
        .iter()
        .find(|c| c.id == clip)
        .unwrap()
        .start;
    assert_eq!(start, ticks(4 * 1920), "a bar on");
}

#[test]
fn what_quantize_rounds_to_is_read_in_a_small_window() {
    let (a, ..) = open(Tool::Pencil, Layout::Piano);
    let hand = Hand::at(a, vec2(720.0, 480.0));
    assert!(hand.says("Note grid: 1/16"));
    assert!(hand.says("Timeline grid: 1/16"));
}

#[test]
fn a_128th_is_drawn_and_taken_hold_of_again() {
    let (mut hand, clip) = roll();
    let pitch = empty_row(&hand, clip);
    hand.click_on("Note grid: 1/16");
    hand.click_on("1/128");
    assert_eq!((hand.size(GridOf::Notes).as_str(), hand.did), ("1/128", 2));
    // From as far off as this it is five points wide.
    let at = hand.note_at(ticks(630), pitch);
    hand.click(at);
    let mine = |hand: &Hand| {
        let notes = hand.notes(clip);
        notes
            .iter()
            .find(|n| n.pitch == pitch)
            .map(|n| (n.start.0, n.len.0))
    };
    assert_eq!(mine(&hand), Some((600, 60)));
    // Pressed beside it rather than on it, it is still what is moved.
    let beside = hand.note_at(ticks(600), pitch) - vec2(0.4, 0.0);
    hand.drag(beside, beside + vec2(150.0, 0.0), NONE);
    assert_eq!(mine(&hand), Some((600 + 1920, 60)));
}

#[test]
fn an_end_of_the_loop_goes_off_the_grid_in_one_drag() {
    use applause_model::transport::TransportCommand;
    let (mut hand, _) = arrange();
    let (start, end) = (ticks(0), ticks(4 * 1920));
    let set = TransportCommand::SetLoop { start, end }.into();
    hand.h
        .state_mut()
        .dispatch(vec![Intent::Command(vec![set])]);
    hand.h.run();
    let foot = TOP + applause_studio::arrange::RULER_H - 3.0;
    let from = pos2(hand.row_at(end, 0).x, foot);
    let end_of = |hand: &Hand| hand.app().session.document().loop_region.unwrap().1 .0;
    hand.drag(from, from + vec2(33.0, 0.0), ALT);
    assert_eq!(hand.did, 1);
    let off = end_of(&hand);
    assert!(off > end.0 && off % 480 != 0, "it is at {off}");
    // Without Alt it goes back to a line.
    let from = pos2(hand.row_at(ticks(off), 0).x, foot);
    hand.drag(from, from + vec2(33.0, 0.0), NONE);
    assert_eq!(end_of(&hand) % 480, 0);
}

#[test]
fn a_recording_goes_off_the_grid_with_alt_whenever_it_is_pressed() {
    let (mut hand, _) = arrange();
    let clip = |hand: &Hand| hand.app().session.document().tracks[1].audio_clips[0].clone();
    let was = clip(&hand);
    let from = hand.row_at(was.start + ticks(2 * 1920), 1);
    hand.drag(from, from + vec2(33.0, 0.0), ALT);
    let now = clip(&hand);
    assert_eq!(hand.did, 1);
    assert!(
        now.start > was.start && now.start.0 % 480 != 0,
        "{:?}",
        now.start
    );
    assert_eq!(
        now.offset_samples, was.offset_samples,
        "and its sound is as it was"
    );
}

#[test]
fn clips_are_put_on_the_grid_with_the_key_that_does_it_to_notes() {
    let (mut hand, clip) = arrange();
    let track = hand.app().session.document().tracks[0].id;
    let start = ticks(3890);
    let moved = applause_model::clip::ClipCommand::Move { track, clip, start }.into();
    hand.h
        .state_mut()
        .dispatch(vec![Intent::Command(vec![moved])]);
    hand.h.run();
    hand.key(NONE, Key::Q);
    let doc = hand.app().session.document();
    let now = doc.tracks[0]
        .clips
        .iter()
        .find(|c| c.id == clip)
        .unwrap()
        .start;
    assert_eq!((now, hand.did), (ticks(3840), 1));
}

#[test]
fn one_grid_is_made_of_the_two_and_one_key_changes_it() {
    let (a, ..) = open(Tool::Pencil, Layout::Piano);
    let mut hand = Hand::at(a, FULL);
    hand.click_on("Note grid: 1/16");
    hand.click_on("Same in the timeline and the notes");
    assert_eq!(hand.did, 2);
    hand.key(NONE, Key::G);
    assert_eq!(hand.size(GridOf::Notes), "1/32");
    assert_eq!(hand.size(GridOf::Timeline), "1/32");
    assert!(
        hand.app().session.prefs().grids_linked,
        "and it is saved with the project"
    );
}

// -- the panel ------------------------------------------------------------

#[test]
fn the_panel_goes_away_by_itself_and_stays_while_the_pointer_is_on_it() {
    let (mut hand, _) = roll();
    hand.key(NONE, Key::G);
    assert_eq!(hand.app().grid_panel.is_up(), Some(GridOf::Notes));
    hand.wait(2.2);
    assert_eq!(hand.app().grid_panel.is_up(), None);

    hand.key(NONE, Key::G);
    let cell = hand.h.get_by_label("1/8").rect().center();
    hand.h.hover_at(cell);
    hand.wait(3.0);
    assert_eq!(hand.app().grid_panel.is_up(), Some(GridOf::Notes));
    hand.click(cell);
    assert_eq!(hand.size(GridOf::Notes), "1/8");
    hand.h.hover_at(pos2(900.0, 600.0));
    hand.wait(1.0);
    assert_eq!(hand.app().grid_panel.is_up(), None);
}

#[test]
fn the_panel_is_never_over_the_notes_or_the_clips() {
    for (layout, of, top) in [
        (Layout::Piano, GridOf::Notes, ROLL_Y0),
        (Layout::Arrange, GridOf::Timeline, ROWS_Y0),
    ] {
        let (a, ..) = open(Tool::Pencil, layout);
        let mut hand = Hand::at(a, FULL);
        hand.key(NONE, Key::G);
        assert_eq!(hand.app().grid_panel.is_up(), Some(of));
        let foot = hand.h.get_by_label("Follows the zoom").rect().max.y;
        assert!(foot < top, "{of:?}: its foot is at {foot}, under {top}");
    }
}

#[test]
fn the_grids_keys_come_to_an_end_at_either_side() {
    let (mut hand, _) = arrange();
    for _ in 0..12 {
        hand.key(NONE, Key::G);
    }
    assert_eq!(hand.size(GridOf::Timeline), "1/128");
    for _ in 0..12 {
        hand.key(SHIFT, Key::G);
    }
    assert_eq!(hand.size(GridOf::Timeline), "4 bars");
}

#[test]
fn a_grid_that_follows_the_zoom_is_as_fine_as_can_be_aimed_at() {
    let (mut hand, _) = roll();
    hand.click_on("Note grid: 1/16");
    hand.click_on("Follows the zoom");
    // A beat is 150 points across, and a 1/16 of it 37.
    assert!(hand.says("Note grid: Auto 1/16"));
    hand.h.state_mut().roll_view.px_per_beat = 1200.0;
    hand.h.run();
    assert!(hand.says("Note grid: Auto 1/128"));
    assert!(hand.says("Timeline grid: 1/16"), "each looks to its own");
    hand.key(SHIFT, Key::G);
    assert!(
        hand.says("Note grid: 1/64"),
        "a key chooses, from what was shown"
    );
}

// -- what is held ---------------------------------------------------------

#[test]
fn what_can_be_held_is_said_while_a_note_is_dragged_and_not_after() {
    let (a, _, clip) = open(Tool::Cursor, Layout::Piano);
    let mut hand = Hand::at(a, FULL);
    let n = hand.notes(clip)[2].clone();
    let from = hand.note_at(n.start + ticks(n.len.0 / 2), n.pitch);
    let to = from + vec2(40.0, 0.0);
    assert!(!hand.says("Alt: off the grid"));
    hand.hold(from, to, NONE);
    assert!(hand.says("Alt: off the grid") && hand.says("Shift: copy"));
    hand.let_go(to);
    assert!(!hand.says("Alt: off the grid") && !hand.says("Shift: copy"));
}

#[test]
fn ctrl_slides_a_recordings_sound_and_can_be_thought_of_late() {
    let (mut hand, _) = arrange();
    let clip = |hand: &Hand| hand.app().session.document().tracks[1].audio_clips[0].clone();
    let was = clip(&hand);
    let from = hand.row_at(was.start + ticks(2 * 1920), 1);
    let to = from - vec2(100.0, 0.0);
    hand.hold(from, to, NONE);
    assert!(hand.says("Ctrl: slide the sound inside"));
    hand.h.input_mut().modifiers = CTRL;
    hand.h.step();
    hand.let_go(to);
    let now = clip(&hand);
    assert_eq!(now.start, was.start);
    let beat = hand.app().session.config().sample_rate as i64 / 2;
    assert!((now.offset_samples - was.offset_samples - beat).abs() < beat / 20);
}

#[test]
fn a_loop_is_drawn_on_the_grid_though_alt_is_what_draws_it() {
    let (mut hand, _) = arrange();
    let y = TOP + 7.0;
    let from = pos2(X0 + 103.0, y);
    hand.drag(from, from + vec2(204.0, 0.0), ALT);
    let (a, b) = hand.app().session.document().loop_region.expect("a loop");
    assert_eq!((a.0 % 480, b.0 % 480), (0, 0));
}

// -- where the notes' grid is ---------------------------------------------

#[test]
fn notes_in_a_tracks_row_have_their_grid_on_the_bar() {
    let (mut a, track, clip) = open(Tool::Cursor, Layout::Arrange);
    a.note_rows.insert(track, applause_studio::arrange::notes::Open::new(240.0));
    a.driver.edit.focus = Focus::Piano(applause_edit::focus::PianoTarget { track, clip });
    let mut hand = Hand::at(a, FULL);
    assert!(hand.says("Note grid: 1/16"));
    hand.key(NONE, Key::G);
    assert!(hand.says("Note grid: 1/32") && hand.says("Timeline grid: 1/16"));
}
