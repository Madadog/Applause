//! **Sheet music, under the hand**: what a click, a drag and a key do to the
//! notes, in the piano roll's place and in the whole score. What the notation
//! says is tested in `applause-music`; this is that the right thing is under
//! the pointer and that the right command comes out.

use applause_studio_shared as _;

use applause_edit::action::Edit;
use applause_edit::score::{name_of, NoteRef};
use applause_edit::Selection;
use applause_model::ids::{ClipId, TrackId};
use applause_model::note::Note;
use applause_model::prefs::{PrefsCommand, Staff};
use applause_studio::app::Layout;
use applause_studio::sheet::Spot;
use applause_studio::{App, Intent};
use applause_time::MusicalTime;
use egui::{pos2, vec2, Event, Key, Modifiers, PointerButton, Pos2};
use egui_kittest::{kittest::Queryable, Harness};

type H = Harness<'static, App>;

const BEAT: i64 = 1920;

fn open(mut app: App) -> H {
    app.mixer = false;
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    applause_studio::app::setup(&h.ctx);
    h.run();
    h
}

fn act(h: &mut H, id: &str) {
    h.state_mut().dispatch(vec![Intent::act(id)]);
    h.run();
}

fn staff(h: &mut H, track: TrackId, staff: Staff) {
    let set = Intent::Prefs(PrefsCommand::SetStaff { track, staff });
    h.state_mut().dispatch(vec![set]);
    h.run();
}

/// Open the first clip of a track in the split pane, as a sheet.
fn in_split(h: &mut H, track: usize) -> (TrackId, ClipId) {
    let t = &h.state().session.document().tracks[track];
    let (track, clip) = (t.id, t.clips[0].id);
    let mut sel = Selection::default();
    sel.select_clip(track, clip);
    h.state_mut()
        .dispatch(vec![Intent::cursor(Edit::Selection(sel))]);
    act(h, "view.editor-split");
    act(h, "view.toggle-sheet");
    (track, clip)
}

fn spot(h: &H) -> &Spot {
    match h.state().layout {
        Layout::Score => &h.state().sheet.score,
        _ => &h.state().sheet.roll,
    }
}

fn notes(h: &H, clip: ClipId) -> Vec<Note> {
    let doc = h.state().session.document();
    let clips = doc.tracks.iter().flat_map(|t| &t.clips);
    let mut notes = clips.filter(|c| c.id == clip).flat_map(|c| &c.notes);
    let mut out: Vec<Note> = notes.by_ref().cloned().collect();
    out.sort_by_key(|n| (n.start, n.pitch));
    out
}

fn place(h: &H, clip: ClipId, n: &Note) -> Pos2 {
    let id: NoteRef = name_of(clip, n.id);
    spot(h).place_of(id).expect("the note is on the page")
}

fn button(h: &mut H, pos: Pos2, button: PointerButton, pressed: bool, modifiers: Modifiers) {
    h.input_mut().modifiers = modifiers;
    h.input_mut().events.push(Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers,
    });
}

fn click_with(h: &mut H, pos: Pos2, b: PointerButton, mods: Modifiers) {
    h.hover_at(pos);
    h.step();
    button(h, pos, b, true, mods);
    h.step();
    button(h, pos, b, false, mods);
    h.step();
    h.input_mut().modifiers = Modifiers::NONE;
    h.run();
}

fn click(h: &mut H, pos: Pos2) {
    click_with(h, pos, PointerButton::Primary, Modifiers::NONE);
}

fn drag(h: &mut H, from: Pos2, to: Pos2) {
    h.hover_at(from);
    h.step();
    button(h, from, PointerButton::Primary, true, Modifiers::NONE);
    h.step();
    for t in [0.4, 0.8, 1.0] {
        h.hover_at(from + (to - from) * t);
        h.step();
    }
    button(h, to, PointerButton::Primary, false, Modifiers::NONE);
    h.run();
}

fn key(h: &mut H, key: Key, mods: Modifiers) {
    h.key_press_modifiers(mods, key);
    h.run();
}

fn chosen(h: &H) -> usize {
    h.state().driver.edit.selection.note_count()
}

#[test]
fn a_click_selects_shift_adds_and_a_rubber_band_takes_what_is_inside() {
    let mut h = open(App::song());
    let (_, clip) = in_split(&mut h, 2);
    let tune = notes(&h, clip);
    let (a, b) = (place(&h, clip, &tune[0]), place(&h, clip, &tune[3]));
    click(&mut h, a);
    assert_eq!(chosen(&h), 1);
    click_with(&mut h, b, PointerButton::Primary, Modifiers::SHIFT);
    assert_eq!(chosen(&h), 2);
    click(&mut h, b);
    assert_eq!(chosen(&h), 1, "and a plain click is that one alone");

    // Round the first four notes, from empty paper to empty paper.
    let sp = spot(&h).sp;
    let from = pos2(a.x - sp * 1.4, a.y - sp * 5.0);
    drag(&mut h, from, pos2(b.x + sp, b.y + sp * 5.0));
    assert_eq!(chosen(&h), 4);
}

#[test]
fn a_drag_moves_a_note_by_the_step_and_its_timing_stays_as_played() {
    let mut h = open(App::recital());
    let (_, clip) = in_split(&mut h, 0);
    let before = notes(&h, clip);
    let at = place(&h, clip, &before[1]);
    let sp = spot(&h).sp;
    // A up two steps in C major is C, three semitones.
    drag(&mut h, at, at - vec2(0.0, sp));
    let after = notes(&h, clip);
    assert_eq!(after[1].pitch, before[1].pitch + 3);
    assert_eq!(after[1].start, before[1].start);
    assert_eq!(after[1].len, before[1].len);
    for (i, (a, b)) in after.iter().zip(&before).enumerate() {
        assert!(i == 1 || a == b, "no other note is touched");
    }
    act(&mut h, "edit.undo");
    assert_eq!(notes(&h, clip), before, "in one step");
}

#[test]
fn the_arrows_move_by_step_shift_by_semitone_and_ctrl_by_octave() {
    let mut h = open(App::song());
    let (_, clip) = in_split(&mut h, 2);
    let first = notes(&h, clip)[0].clone();
    assert_eq!(first.pitch, 76);
    let at = place(&h, clip, &first);
    click(&mut h, at);
    let pitch = |h: &H| notes(h, clip)[0].pitch;
    key(&mut h, Key::ArrowUp, Modifiers::NONE);
    assert_eq!(pitch(&h), 77, "E up a step is F");
    key(&mut h, Key::ArrowUp, Modifiers::NONE);
    assert_eq!(pitch(&h), 79, "and F up a step is G");
    key(&mut h, Key::ArrowUp, Modifiers::SHIFT);
    assert_eq!(pitch(&h), 80);
    key(&mut h, Key::ArrowDown, Modifiers::COMMAND);
    assert_eq!(pitch(&h), 68);

    // Left and right go from note to note, and change nothing.
    let held = notes(&h, clip);
    key(&mut h, Key::ArrowRight, Modifiers::NONE);
    let sel = &h.state().driver.edit.selection;
    assert!(sel.notes(clip).unwrap().contains(held[1].id));
    assert_eq!(notes(&h, clip), held);
}

#[test]
fn a_number_gives_the_selected_note_that_length_and_a_clean_place() {
    let mut h = open(App::recital());
    let (_, clip) = in_split(&mut h, 0);
    let before = notes(&h, clip);
    assert_ne!(before[1].start.0 % (BEAT / 2), 0, "played off the beat");
    let at = place(&h, clip, &before[1]);
    click(&mut h, at);
    key(&mut h, Key::Num3, Modifiers::NONE);
    let n = notes(&h, clip)[1].clone();
    assert_eq!((n.start.0, n.len.0), (BEAT * 3 / 2, BEAT / 4));
    key(&mut h, Key::Period, Modifiers::NONE);
    assert_eq!(notes(&h, clip)[1].len.0, BEAT * 3 / 8);
    assert_eq!(notes(&h, clip)[2], before[2], "the next one is left alone");
}

#[test]
fn notes_are_written_with_the_pointer_where_the_staff_says() {
    let mut h = open(App::song());
    let (track, clip) = in_split(&mut h, 2);
    let before = notes(&h, clip).len();
    h.get_by_label("Write").click();
    h.run();
    assert!(h.state().sheet.writing);
    key(&mut h, Key::Num4, Modifiers::NONE);

    // Under the third note of bar 3, an E, on the bottom line.
    let tune = notes(&h, clip);
    let third = (tune.iter()).find(|n| n.start.0 == BEAT * 11).unwrap();
    let (x, top) = (place(&h, clip, third).x, staff_top(&h, third, clip));
    let sp = spot(&h).sp;
    click(&mut h, pos2(x, top + sp * 4.0));
    let after = notes(&h, clip);
    assert_eq!(after.len(), before + 1);
    let new = (after.iter()).find(|n| !tune.contains(n)).unwrap();
    assert_eq!(
        (new.start.0, new.len.0, new.pitch),
        (BEAT * 11, BEAT / 2, 64)
    );
    assert_eq!(h.state().sheet.caret.unwrap().track, track);

    // And then by letter: the G nearest, where the last one ended.
    key(&mut h, Key::G, Modifiers::NONE);
    let after = notes(&h, clip);
    let at = BEAT * 11 + BEAT / 2;
    let new = after.iter().find(|n| n.start.0 == at && !tune.contains(n));
    assert_eq!(new.map(|n| (n.pitch, n.len.0)), Some((67, BEAT / 2)));
    // With Shift, B joins it, and 0 leaves a rest.
    key(&mut h, Key::B, Modifiers::SHIFT);
    let chord = |h: &H| notes(h, clip).iter().filter(|n| n.start.0 == at).count();
    assert_eq!(chord(&h), 2);
    let caret = h.state().sheet.caret.unwrap().at;
    key(&mut h, Key::Num0, Modifiers::NONE);
    assert_eq!(h.state().sheet.caret.unwrap().at, caret + BEAT / 2);

    key(&mut h, Key::Escape, Modifiers::NONE);
    assert!(!h.state().sheet.writing, "Escape puts the pen down first");
    assert_eq!(h.state().layout, Layout::Split);
}

/// The top line of the staff a note is on.
fn staff_top(h: &H, n: &Note, clip: ClipId) -> f32 {
    let spot = spot(h);
    let (at, _, head) = spot
        .heads()
        .find(|(_, _, x)| x.id == name_of(clip, n.id))
        .unwrap();
    at.y - head.y * spot.sp
}

#[test]
fn a_right_click_erases_and_delete_does_as_in_the_roll() {
    let mut h = open(App::song());
    let (_, clip) = in_split(&mut h, 2);
    let before = notes(&h, clip);
    let at = place(&h, clip, &before[2]);
    click_with(&mut h, at, PointerButton::Secondary, Modifiers::NONE);
    assert_eq!(notes(&h, clip).len(), before.len() - 1);
    let at = place(&h, clip, &before[0]);
    click(&mut h, at);
    key(&mut h, Key::Delete, Modifiers::NONE);
    assert_eq!(notes(&h, clip).len(), before.len() - 2);
}

#[test]
fn going_from_roll_to_sheet_and_back_keeps_the_selection_and_the_place() {
    let mut h = open(App::song());
    let (_, clip) = in_split(&mut h, 2);
    let tune = notes(&h, clip);
    let at = place(&h, clip, &tune[1]);
    click(&mut h, at);
    let view = h.state().view.clone();
    let targets = h.state().piano_targets();
    // Two are called that: the layout's, and after it the sheet's own.
    h.get_all_by_label("Roll").last().unwrap().click();
    h.run();
    assert!(!h.state().sheet.on);
    assert_eq!(chosen(&h), 1);
    assert_eq!(h.state().view, view);
    assert_eq!(h.state().piano_targets(), targets);
    // The menu is called that too; the roll's is after it.
    h.get_all_by_label("Sheet").last().unwrap().click();
    h.run();
    assert!(
        h.state().sheet.on,
        "from the button down the side of the roll"
    );
    assert_eq!(chosen(&h), 1);
    assert_eq!(notes(&h, clip), tune);
}

#[test]
fn the_bars_of_a_sheet_in_the_split_pane_are_under_the_arrangements() {
    let mut h = open(App::song());
    in_split(&mut h, 2);
    let view = h.state().view.clone();
    let spot = spot(&h);
    for p in &spot.lines[0].bars {
        let at = MusicalTime(spot.score.bars()[p.bar].at);
        assert!((view.x_of(at) - p.x).abs() < 1.0, "bar {}", p.bar + 1);
    }
}

#[test]
fn the_whole_score_has_every_midi_track_and_puts_the_playhead_where_it_is_clicked() {
    let mut h = open(App::song());
    act(&mut h, "view.editor-score");
    assert_eq!(spot(&h).frame.groups.len(), 5);
    for pages in [false, true] {
        assert_eq!(h.state().sheet.pages, pages);
        // Just over the tune's first note in the third bar.
        let tune = h.state().session.document().tracks[2].clips[0].id;
        let n = notes(&h, tune);
        let n = n.iter().find(|n| n.start.0 == BEAT * 8).unwrap();
        let at = place(&h, tune, n) - vec2(0.0, spot(&h).sp * 3.0);
        click(&mut h, at);
        let head = h.state().session.transient().playhead.0;
        assert!((head - BEAT * 8).abs() < BEAT / 8, "{head}, pages {pages}");
        act(&mut h, "sheet.toggle-pages");
    }
    // One fewer when one is left out.
    let drums = h.state().session.document().tracks[4].id;
    staff(&mut h, drums, Staff { hidden: true, ..Staff::default() });
    assert_eq!(spot(&h).frame.groups.len(), 4);
}

#[test]
fn a_click_in_the_score_opens_that_clip_in_the_piano_roll() {
    let mut h = open(App::song());
    act(&mut h, "view.editor-score");
    let bass = h.state().session.document().tracks[1].clips[0].id;
    let at = place(&h, bass, &notes(&h, bass)[0]);
    click(&mut h, at);
    act(&mut h, "view.editor-piano");
    assert_eq!(h.state().piano_targets()[0].clip, bass);
}

#[test]
fn the_playhead_is_kept_on_the_page_while_it_plays() {
    let mut h = open(App::song());
    act(&mut h, "view.editor-score");
    act(&mut h, "sheet.toggle-pages");
    h.state_mut().sheet.size = 12.0;
    h.run();
    h.state_mut().follow = true;
    let last = MusicalTime(BEAT * 4 * 14);
    h.state_mut().dispatch(vec![
        Intent::Live(applause_model::TransientCommand::Locate { at: last }),
        Intent::act("transport.play"),
    ]);
    // The engine is what says where it is.
    for _ in 0..3 {
        h.state_mut()
            .session
            .render(&mut [0.0; 256], &mut [0.0; 256]);
        h.step();
    }
    let spot = spot(&h);
    let last = h.state().session.transient().playhead;
    assert!(last.0 >= BEAT * 4 * 14);
    let on = (spot.lines.iter())
        .filter(|l| l.y >= 0.0)
        .any(|l| l.x_of(last.0, spot.score.bars(), spot.sp).is_some());
    let t = h.state().session.transient();
    assert!(on, "scrolled to {} of {:?} {t:?}", spot.scroll, spot.canvas);
}

#[test]
fn letters_are_the_usual_shortcuts_unless_notes_are_being_written() {
    let mut h = open(App::song());
    let (_, clip) = in_split(&mut h, 2);
    let tune = notes(&h, clip);
    let at = place(&h, clip, &tune[0]);
    click(&mut h, at);
    let grid = |h: &H| h.state().driver.edit.notes.grid;
    let was = grid(&h);
    key(&mut h, Key::G, Modifiers::NONE);
    assert_ne!(grid(&h), was, "g is the notes' grid");
    assert_eq!(notes(&h, clip), tune, "and writes nothing");
}

#[test]
fn a_dot_a_tie_and_a_clean_place_are_each_one_undo_step() {
    let mut h = open(App::recital());
    let (_, clip) = in_split(&mut h, 0);
    let before = notes(&h, clip);
    let at = place(&h, clip, &before[1]);
    click(&mut h, at);
    // Tied to another as long as the length in hand, which is a quarter.
    for (verb, k) in [
        ("clean", None),
        ("dot", Some(Key::Period)),
        ("tie", Some(Key::T)),
    ] {
        let held = notes(&h, clip);
        match k {
            Some(k) => key(&mut h, k, Modifiers::NONE),
            None => act(&mut h, "note.play-as-written"),
        }
        let now = notes(&h, clip);
        assert_ne!(now, held, "{verb} did something");
        assert_eq!(now.len(), held.len(), "{verb}");
        let others = |n: &[Note]| -> Vec<Note> {
            n.iter().filter(|n| n.id != before[1].id).cloned().collect()
        };
        assert_eq!(others(&now), others(&held), "{verb} left the rest alone");
        act(&mut h, "edit.undo");
        assert_eq!(notes(&h, clip), held, "{verb} undone in one step");
    }
}

#[test]
fn notes_copied_on_a_sheet_are_pasted_at_the_playhead() {
    let mut h = open(App::song());
    let (_, clip) = in_split(&mut h, 2);
    let before = notes(&h, clip);
    let at = place(&h, clip, &before[0]);
    click(&mut h, at);
    act(&mut h, "edit.copy");
    let to = MusicalTime(BEAT * 4 * 6 + BEAT * 3);
    h.state_mut().dispatch(vec![Intent::Live(
        applause_model::TransientCommand::Locate { at: to },
    )]);
    h.run();
    act(&mut h, "edit.paste");
    let after = notes(&h, clip);
    assert_eq!(after.len(), before.len() + 1);
    let new = after.iter().find(|n| !before.contains(n)).unwrap();
    assert_eq!((new.start, new.pitch), (to, before[0].pitch));
    place(&h, clip, new);
}

#[test]
fn a_popped_out_sheet_is_edited_in_its_own_window() {
    let mut h = open(App::recital());
    let (_, clip) = in_split(&mut h, 0);
    act(&mut h, "view.detach-piano");
    assert!(h.state().roll_detached);
    let before = notes(&h, clip);
    let at = place(&h, clip, &before[1]);
    let sp = spot(&h).sp;
    drag(&mut h, at, at - vec2(0.0, sp));
    let after = notes(&h, clip);
    assert_eq!(after[1].pitch, before[1].pitch + 3);
    assert_eq!(after[1].start, before[1].start);
    assert!(h.state().roll_detached, "and it is still out there");
}

#[test]
fn two_projects_side_by_side_have_a_sheet_each() {
    let mut app = App::song();
    app.mixer = false;
    let first = app.front();
    let mut session = app.session.beside();
    applause_studio::fixture::recital(&mut session);
    let second = app.add_tab(session);
    let mut h = open(app);
    h.state_mut().switch_to(first);
    h.state_mut().open_beside(second);
    h.run();
    for (id, staves) in [(first, 5), (second, 4)] {
        h.state_mut().switch_to(id);
        act(&mut h, "view.editor-score");
        assert_eq!(h.state().sheet.score.frame.groups.len(), staves);
    }
    // Pages in one are not pages in the other, and a click lands in its own.
    act(&mut h, "sheet.toggle-pages");
    let flute = h.state().session.document().tracks[0].clips[0].id;
    let n = notes(&h, flute)[1].clone();
    let there = place(&h, flute, &n);
    h.state_mut().switch_to(first);
    h.run();
    assert!(!h.state().sheet.pages);
    click(&mut h, there);
    assert_eq!(h.state().front(), second, "the pane that was clicked");
    let sel = &h.state().driver.edit.selection;
    assert!(sel.notes(flute).is_some_and(|s| s.contains(n.id)));
}

#[test]
fn a_clef_chosen_for_a_track_is_the_one_it_is_written_in() {
    use applause_edit::score::{Clef, Setting};
    let mut h = open(App::song());
    act(&mut h, "view.editor-score");
    let tune = h.state().session.document().tracks[2].id;
    let clefs = |h: &mut H| {
        let part = h.state_mut().sheet.score.score.part(tune);
        part.unwrap().clefs().to_vec()
    };
    assert_eq!(clefs(&mut h), [Clef::Treble]);
    let before = h.state().session.revision();
    let clef = Setting::One(Clef::Bass);
    staff(&mut h, tune, Staff { clef, ..Staff::default() });
    assert_eq!(clefs(&mut h), [Clef::Bass]);
    assert_eq!(
        h.state().session.revision(),
        before,
        "and nothing is edited"
    );
}

#[test]
fn words_have_a_line_of_their_own_under_the_notes() {
    let mut h = open(App::demo(applause_studio::fixture::Shape::demo()));
    let (track, clip) = in_split(&mut h, 0);
    let tall = spot(&h).frame.height;
    assert_eq!(spot(&h).frame.groups[0].words, None);
    let n = notes(&h, clip)[0].clone();
    let mut sel = Selection::default();
    sel.select_clip(track, clip);
    sel.add_note(clip, n.id);
    h.state_mut()
        .dispatch(vec![Intent::cursor(Edit::Selection(sel))]);
    let word = applause_edit::Value::Text("la-".into());
    h.state_mut()
        .dispatch(vec![Intent::act_with("note.write", word)]);
    h.run();
    assert_eq!(notes(&h, clip)[0].expression.mark, "la-");
    let frame = &spot(&h).frame;
    assert!(frame.height > tall);
    let y = frame.groups[0].words.expect("a line for the words");
    // Clear of the staff over it, and inside the page.
    let staff = &frame.staves[frame.groups[0].staves.end - 1];
    assert!(y > staff.y + 5.0 && y < frame.height);
    let words = spot(&h).score.words(track).expect("the words");
    assert_eq!(words.of[&name_of(clip, n.id)], "la-");
    let shown = &spot(&h).lines[0].bars[0].laid;
    assert_eq!(shown.words()[0].notes, [name_of(clip, n.id)]);
    act(&mut h, "note.unwrite");
    assert_eq!(spot(&h).frame.height, tall);
}

/// What one letter after another of a page's text says, by the fonts' own
/// account of themselves, and how many pages there are.
fn read_pdf(path: &std::path::Path) -> (String, usize) {
    let file = std::fs::read(path).expect("it was written");
    assert!(file.starts_with(b"%PDF-1.4"));
    let text = String::from_utf8_lossy(&file);
    // Every object is where the table at the end says.
    let start = text.rsplit("startxref\n").next().unwrap();
    let start: usize = start.lines().next().unwrap().parse().unwrap();
    let table = std::str::from_utf8(&file[start..]).unwrap();
    let places = table.lines().filter(|l| l.ends_with(" 00000 n "));
    let mut streams = Vec::new();
    for (i, l) in places.enumerate() {
        let at: usize = l[..10].parse().unwrap();
        let what = &file[at..];
        assert!(what.starts_with(format!("{} 0 obj\n", i + 1).as_bytes()));
        let end = what.windows(6).position(|w| w == b"endobj").unwrap();
        let begun = what[..end].windows(7).position(|w| w == b"stream\n");
        streams.push(begun.map_or(String::new(), |b| {
            let packed = &what[b + 7..end];
            let out = miniz_oxide::inflate::decompress_to_vec_zlib(packed);
            String::from_utf8(out.expect("it unpacks")).unwrap()
        }));
    }
    let says: std::collections::BTreeMap<String, Vec<char>> = (text.lines())
        .filter(|l| l.contains("/Subtype /Type3"))
        .enumerate()
        .map(|(i, l)| {
            let map = l.split("/ToUnicode ").nth(1).unwrap();
            let map: usize = map.split(' ').next().unwrap().parse().unwrap();
            let chars = streams[map - 1].lines().filter(|l| l.matches('<').count() == 2);
            let chars = chars.filter(|l| !l.contains("begin")).map(|l| {
                let hex = l.rsplit('<').next().unwrap().trim_end_matches('>');
                char::from_u32(u32::from_str_radix(hex, 16).unwrap_or(0)).unwrap_or('?')
            });
            (i.to_string(), chars.collect())
        })
        .collect();
    let names = text.lines().find(|l| l.starts_with("<< /") && l.contains(".0 "));
    let names = names.unwrap().split('/').skip(1);
    let order: Vec<&str> = names.map(|n| n.split(' ').next().unwrap()).collect();
    let mut out = String::new();
    for page in streams.iter().filter(|s| s.contains(" Tf\n")) {
        let mut font = 0;
        for l in page.lines() {
            if let Some(name) = l.strip_suffix(" Tf") {
                let name = name[1..].split(' ').next().unwrap();
                font = order.iter().position(|o| *o == name).unwrap();
            } else if let Some(c) = l.strip_suffix("> Tj") {
                let i = usize::from_str_radix(&c[c.len() - 2..], 16).unwrap();
                out.push(says[&font.to_string()][i]);
            } else if l == "ET" {
                out.push('\n');
            }
        }
    }
    (out, text.matches("/Type /Page /").count())
}

#[test]
fn the_score_is_printed_with_its_words_and_each_player_has_a_part() {
    let mut h = open(App::recital());
    // Two letters that the font draws as one, and a sign from another font.
    let first = h.state().session.document().tracks[0].id;
    h.state_mut().driver.edit.selection.select_track(first);
    (h.state_mut()).dispatch(vec![Intent::act_with(
        "track.rename-selected",
        applause_edit::Value::Text("Fine fife → high".into()),
    )]);
    h.run();
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("all.pdf");
    let path = |p: &std::path::Path| applause_edit::Value::Text(p.to_string_lossy().into_owned());
    let say = |h: &mut H, id: &str, to: &std::path::Path| {
        let intent = Intent::act_with(id, path(to));
        h.state_mut().dispatch(vec![intent]);
        h.run();
    };
    say(&mut h, "project.export-score-pdf", &to);
    let (text, pages) = read_pdf(&to);
    let doc = h.state().session.document();
    let players: Vec<String> = (doc.tracks.iter())
        .filter(|t| t.clips.iter().any(|c| !c.notes.is_empty()))
        .map(|t| t.name.to_string())
        .collect();
    assert!(players.len() > 1 && pages > 0);
    for name in &players {
        assert!(text.contains(name.as_str()), "{name} is beside its staves");
    }
    // A clef and a notehead, from the music font.
    assert!(text.contains('\u{E050}') && text.contains('\u{E0A4}'));

    // One left out on the sheet has no part either.
    let gone = doc.tracks.iter().find(|t| t.name == players[0].as_str()).unwrap().id;
    staff(&mut h, gone, Staff { hidden: true, ..Staff::default() });
    let parts = dir.path().join("parts");
    std::fs::create_dir(&parts).unwrap();
    say(&mut h, "project.export-parts-pdf", &parts);
    let mut files: Vec<_> = std::fs::read_dir(&parts).unwrap().map(|f| f.unwrap().path()).collect();
    files.sort();
    assert_eq!(files.len(), players.len() - 1, "{}", h.state().status);
    for name in &players[1..] {
        let file = files.iter().find(|f| f.to_string_lossy().contains(name.as_str()));
        let (text, _) = read_pdf(file.expect("a file with the player's name"));
        let others = players.iter().filter(|o| *o != name && !name.contains(o.as_str()));
        assert!(text.contains(name.as_str()));
        for other in others {
            assert!(!text.contains(other.as_str()), "{other} is not in {name}'s");
        }
    }
    if let Some(keep) = std::env::var_os("KEEP_PDFS") {
        let keep = std::path::PathBuf::from(keep);
        std::fs::copy(&to, keep.join("all.pdf")).unwrap();
        for f in files {
            std::fs::copy(&f, keep.join(f.file_name().unwrap())).unwrap();
        }
    }
}

#[test]
fn bars_of_rest_in_a_row_are_one_sign_in_a_part_and_written_out_in_the_score() {
    let mut h = open(App::song());
    let track = &h.state().session.document().tracks[2];
    let (id, name, clip) = (track.id, track.name.to_string(), track.clips[1].clone());
    // Its first eight bars, twenty of nothing, and eight more.
    let bar = 4 * BEAT;
    assert_eq!(clip.start.0, 8 * bar);
    let start = MusicalTime(28 * bar);
    let moved = applause_model::clip::ClipCommand::Move { track: id, clip: clip.id, start };
    h.state_mut().dispatch(vec![Intent::Command(vec![moved.into()])]);
    h.run();
    let dir = tempfile::tempdir().unwrap();
    let path = |p: &std::path::Path| applause_edit::Value::Text(p.to_string_lossy().into_owned());
    let all = dir.path().join("all.pdf");
    let score = Intent::act_with("project.export-score-pdf", path(&all));
    let parts = Intent::act_with("project.export-parts-pdf", path(dir.path()));
    h.state_mut().dispatch(vec![score, parts]);
    h.run();
    let part = std::fs::read_dir(dir.path()).unwrap().map(|f| f.unwrap().path());
    let part = part.into_iter().find(|f| f.to_string_lossy().ends_with(&format!("- {name}.pdf")));
    let part = part.expect("its part");
    // The digits of a 2 and a 0, one sign each, as a meter's are.
    let twenty = "\u{E082}\n\u{E080}";
    assert!(read_pdf(&part).0.contains(twenty), "{}", read_pdf(&part).0);
    assert!(!read_pdf(&all).0.contains(twenty));
    if let Some(keep) = std::env::var_os("KEEP_PDFS") {
        std::fs::copy(&part, std::path::Path::new(&keep).join("rests.pdf")).unwrap();
        std::fs::copy(&all, std::path::Path::new(&keep).join("song.pdf")).unwrap();
    }
}

#[test]
fn a_track_has_tablature_that_can_be_clicked_and_is_kept_with_the_project() {
    use applause_edit::score::Tab;
    let mut h = open(App::song());
    let (track, clip) = in_split(&mut h, 2);
    assert!(spot(&h).frets().is_empty());
    let tall = spot(&h).frame.height;
    let before = h.state().session.revision();
    staff(&mut h, track, Staff { tab: Some(Tab::default()), ..Staff::default() });
    assert_eq!(h.state().session.revision(), before, "a reading is no edit");
    assert!(spot(&h).frame.height > tall + 6.0);

    // Every number says the note it is written for.
    let all = notes(&h, clip);
    let open = [40, 45, 50, 55, 59, 64];
    let frets = spot(&h).frets();
    let ours = |id: NoteRef| all.iter().find(|n| name_of(clip, n.id) == id);
    let here: Vec<_> = frets.iter().filter(|(_, id, _)| ours(*id).is_some()).collect();
    assert!(here.len() > 4, "{}", here.len());
    for (_, id, p) in &here {
        assert_eq!(open[p.string as usize] + p.fret, ours(*id).unwrap().pitch);
    }
    // And is that note under the hand.
    let (at, id, _) = *here[2];
    click(&mut h, at);
    assert_eq!(chosen(&h), 1);
    let sel = &h.state().driver.edit.selection;
    let n = ours(id).unwrap();
    assert!(sel.notes(clip).is_some_and(|s| s.contains(n.id)));

    // Dragged to the next string that has it, it stays there.
    let p = here[2].2;
    let down = vec2(0.0, spot(&h).sp * 1.5);
    drag(&mut h, at, at + down);
    let string = |h: &H| {
        let n = notes(h, clip).into_iter().find(|n| name_of(clip, n.id) == id).unwrap();
        (n.pitch, n.expression.string)
    };
    assert_eq!(string(&h), (open[p.string as usize] + p.fret, Some(p.string - 1)));
    let there = |h: &H| spot(h).frets().iter().find(|f| f.1 == id).unwrap().2;
    assert_eq!(there(&h).string, p.string - 1);
    assert_eq!(open[p.string as usize - 1] + there(&h).fret, string(&h).0);
    key(&mut h, Key::ArrowUp, Modifiers::ALT);
    assert_eq!(string(&h).1, Some(p.string));
    act(&mut h, "note.string-any");
    assert_eq!(string(&h).1, None);

    // A click among the strings writes nothing: there is no step to read there.
    act(&mut h, "sheet.toggle-writing");
    click(&mut h, pos2(at.x + 9.0, at.y + 2.0));
    assert_eq!(notes(&h, clip).len(), all.len());

    // Four strings of a bass, and a capo over six.
    let bass = Some(Tab::of(&[28, 33, 38, 43], 0));
    staff(&mut h, track, Staff { tab: bass, ..Staff::default() });
    let strings = |h: &H| spot(h).frame.groups[0].tab.clone().unwrap();
    assert_eq!(strings(&h).names, ["E", "A", "D", "G"]);
    let capo = Some(Tab::of(&open, 3));
    staff(&mut h, track, Staff { tab: capo, ..Staff::default() });
    assert_eq!(strings(&h).capo, 3);

    let kept = serde_json::to_string(h.state().session.prefs()).unwrap();
    let read: applause_model::SessionPrefs = serde_json::from_str(&kept).unwrap();
    assert_eq!(read.staff(track).tab, capo);
}

#[test]
fn a_part_is_printed_with_its_tablature() {
    use applause_edit::score::Tab;
    let mut h = open(App::recital());
    let track = h.state().session.document().tracks[2].id;
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("bass.pdf");
    let tab = Some(Tab::of(&[28, 33, 38, 43], 2));
    staff(&mut h, track, Staff { tab, ..Staff::default() });
    let path = applause_edit::Value::Text(to.to_string_lossy().into_owned());
    h.state_mut().dispatch(vec![Intent::act_with("project.export-score-pdf", path)]);
    h.run();
    let (text, _) = read_pdf(&to);
    assert!(text.contains("Capo 2"));
    if let Some(keep) = std::env::var_os("KEEP_PDFS") {
        std::fs::copy(&to, std::path::Path::new(&keep).join("tab.pdf")).unwrap();
    }
}

#[test]
fn the_whole_score_is_selected_at_once_and_given_dynamics_by_a_press() {
    let mut h = open(App::recital());
    act(&mut h, "view.editor-score");
    let (track, clip) = {
        let t = &h.state().session.document().tracks[0];
        (t.id, t.clips.iter().find(|c| !c.notes.is_empty()).unwrap().id)
    };
    let n = notes(&h, clip)[0].clone();
    let at = place(&h, clip, &n);
    click(&mut h, at);
    assert_eq!(chosen(&h), 1);
    key(&mut h, Key::A, Modifiers::COMMAND);
    let all: usize = (h.state().session.document().tracks.iter())
        .flat_map(|t| &t.clips)
        .map(|c| c.notes.len())
        .sum();
    assert_eq!(chosen(&h), all, "more than the clip that is open");

    h.get_by_label("Dynamics").click();
    h.run();
    h.get_by_label("pp").click();
    h.run();
    assert!(h.query_by_label("pp").is_none(), "the list closes");
    let quiet = applause_edit::score::loudness::Level::Pp;
    assert!(notes(&h, clip).iter().all(|n| n.velocity == quiet.velocity()));
    let marks = |h: &H| {
        let g = spot(h).frame.groups.iter().find(|g| g.track == track);
        g.expect("the staff").loud.is_some()
    };
    assert!(marks(&h));

    // On paper as well.
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("loud.pdf");
    let path = applause_edit::Value::Text(to.to_string_lossy().into_owned());
    (h.state_mut()).dispatch(vec![Intent::act_with("project.export-score-pdf", path)]);
    h.run();
    assert!(read_pdf(&to).0.contains('\u{E52B}'));
}

#[test]
fn the_first_letter_typed_on_an_empty_staff_is_on_it() {
    let mut h = open(App::song());
    let all: Vec<applause_model::document::Command> = (h.state().session.document().tracks.iter())
        .flat_map(|t| t.clips.iter().flat_map(move |c| c.notes.iter().map(move |n| (t.id, c.id, n.id))))
        .map(|(track, clip, note)| applause_model::note::NoteCommand::Remove { track, clip, note }.into())
        .collect();
    h.state_mut().session.edit_all(all);
    act(&mut h, "view.editor-score");
    act(&mut h, "sheet.toggle-writing");
    key(&mut h, Key::C, Modifiers::NONE);
    let new: Vec<u8> = (h.state().session.document().tracks.iter())
        .flat_map(|t| &t.clips)
        .flat_map(|c| c.notes.iter().map(|n| n.pitch))
        .collect();
    assert_eq!(new, [72], "the C inside the staff");
}
