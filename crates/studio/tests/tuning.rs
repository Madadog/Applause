//! **Tunings and exact ratios in the piano roll**, by hand: notes drawn and
//! moved to ratios, heard as they are written, and the rows of a song that is not
//! in twelve equal steps.

use applause_studio_shared as _;

use applause_edit::ops::tonal::Hold;
use applause_edit::action::{Edit, Value};
use applause_edit::focus::{Focus, PianoTarget};
use applause_model::document::Command;
use applause_model::ids::{ClipId, TrackId};
use applause_model::note::{Note, NoteCommand};
use applause_studio::app::Layout;
use applause_studio::fixture::Shape;
use applause_studio::settings::Tool;
use applause_studio::{App, Intent};
use applause_time::{MusicalTime, PPQN};
use egui::{pos2, Modifiers, Pos2};
use egui_kittest::{kittest::Queryable, Harness};

const X0: f32 = 184.0 + applause_studio::sidebar_tabs::RAIL_W;
const Y0: f32 = 61.0
    + applause_studio::piano::STRIP_H
    + applause_studio::piano::RULER_H
    + applause_studio::chord_lane::CHORDS_H;

struct Bench {
    h: Harness<'static, App>,
    track: TrackId,
    clip: ClipId,
}

fn beats(b: f64) -> MusicalTime {
    MusicalTime((b * PPQN as f64) as i64)
}

impl Bench {
    /// The full roll of a clip with these in it: `(key, beat, beats long)`.
    fn with(notes: &[(u8, f64, f64)]) -> Self {
        Self::built(notes, Harness::builder())
    }

    /// The same, to be looked at.
    fn seen(notes: &[(u8, f64, f64)]) -> Self {
        let mut b = Self::built(notes, Harness::builder().wgpu());
        applause_studio::app::setup(&b.h.ctx);
        b.h.run_steps(4);
        b
    }

    fn built(notes: &[(u8, f64, f64)], builder: egui_kittest::HarnessBuilder<App>) -> Self {
        let mut a = App::demo(Shape::demo());
        let track = a.session.document().tracks[0].id;
        let clip = a.session.document().tracks[0].clips[0].id;
        a.driver.edit.selection.select_clip(track, clip);
        a.layout = Layout::Piano;
        a.mixer = false;
        a.roll_view.px_per_beat = 150.0;
        a.settings.roll_tools.tool = Tool::Pencil;
        a.settings.roll_tools.hold = Hold::Ratio;
        let h = builder
            .with_size(egui::vec2(1280.0, 800.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
        let mut b = Self { h, track, clip };
        let gone = b.notes().into_iter().map(|n| NoteCommand::Remove { track, clip, note: n.id }.into());
        let mut cmds: Vec<Command> = gone.collect();
        for &(pitch, start, len) in notes {
            let note = b.h.state_mut().session.ids().note();
            let (start, len) = (beats(start), beats(len));
            cmds.push(NoteCommand::Add { track, clip, note, pitch, start, len, velocity: 0.7 }.into());
        }
        b.h.state_mut().dispatch(vec![
            Intent::Command(cmds),
            Intent::cursor(Edit::Focus(Focus::Piano(PianoTarget { track, clip }))),
        ]);
        b.h.step();
        b.h.step();
        b
    }

    fn notes(&self) -> Vec<Note> {
        let t = self.h.state().session.document().track(self.track).unwrap();
        t.clips.iter().find(|c| c.id == self.clip).unwrap().notes.clone()
    }

    /// Each note as its key and what it is off that, lowest first.
    fn keys(&self) -> Vec<(u8, f32)> {
        let mut all: Vec<_> = self.notes().iter().map(|n| (n.pitch, n.expression.tune)).collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    }

    /// A place in the clip, `up` rows over the middle of a key's.
    fn at(&self, beat: f64, key: u8, up: f32) -> Pos2 {
        let s = self.h.state();
        let t = s.session.document().track(self.track).unwrap();
        let start = t.clips.iter().find(|c| c.id == self.clip).unwrap().start;
        let (h, key_h) = (s.roll_height(), s.pitch().key_h);
        let y = s.pitch().y_of(key, h) + (0.5 - up) * key_h;
        pos2(X0 + s.roll_time().x_of(start + beats(beat)), Y0 + y)
    }

    fn press(&mut self, at: Pos2) {
        self.h.hover_at(at);
        self.h.step();
        self.h.drag_at(at);
        self.h.step();
    }

    fn click(&mut self, at: Pos2) {
        self.press(at);
        self.h.drop_at(at);
        self.h.step();
    }

    fn drag(&mut self, from: Pos2, to: Pos2, mods: Modifiers) {
        self.press(from);
        self.h.input_mut().modifiers = mods;
        self.h.hover_at(to);
        self.h.step();
        self.h.step();
        self.h.drop_at(to);
        self.h.step();
        self.h.input_mut().modifiers = Modifiers::NONE;
        self.h.step();
    }

    fn act(&mut self, verb: &str, value: &str) {
        let value = Value::Text(value.into());
        self.h.state_mut().dispatch(vec![Intent::act_with(verb, value)]);
        self.h.step();
        self.h.step();
    }
}

fn near(got: &[(u8, f32)], want: &[(u8, f32)]) {
    let same = got.len() == want.len()
        && got.iter().zip(want).all(|(a, b)| a.0 == b.0 && (a.1 - b.1).abs() < 0.01);
    assert!(same, "{got:?} and not {want:?}");
}

#[test]
fn a_note_drawn_over_another_is_at_the_ratio_nearest_to_the_pointer() {
    let mut b = Bench::with(&[(60, 1.0, 2.0)]);
    // On E's row: 5/4, which is fourteen cents under it. On G's: 3/2.
    let (e, g) = (b.at(1.1, 64, 0.0), b.at(1.1, 67, 0.0));
    b.click(e);
    near(&b.keys(), &[(60, 0.0), (64, -13.6863)]);
    b.click(g);
    near(&b.keys(), &[(60, 0.0), (64, -13.6863), (67, 1.955)]);
    // A press there again takes hold of it and writes nothing.
    b.click(g);
    assert_eq!(b.notes().len(), 3);
    // Under the E flat of it, 7/6 and 6/5 are told apart by how high the hand is.
    let b_flat = b.at(1.1, 63, -0.5);
    b.h.state_mut().settings.roll_tools.limit = 7;
    b.click(b_flat);
    near(&b.keys()[1..2], &[(63, -33.1291)]);
}

#[test]
fn with_no_note_to_measure_from_a_note_is_on_its_key_and_alt_lets_go() {
    let mut b = Bench::with(&[]);
    let first = b.at(1.1, 60, 0.3);
    b.click(first);
    near(&b.keys(), &[(60, 0.0)]);
    let e = b.at(1.1, 64, 0.0);
    b.h.hover_at(e);
    b.h.input_mut().modifiers = Modifiers::ALT;
    b.click(e);
    near(&b.keys(), &[(60, 0.0), (64, 0.0)]);
}

#[test]
fn a_chord_drawn_is_exact_from_its_root() {
    let mut b = Bench::with(&[]);
    b.h.state_mut().settings.roll_tools.chords = true;
    b.h.state_mut().settings.roll_tools.stamp.kind =
        applause_edit::ops::tonal::Kind::Of(applause_edit::harmony::Quality::Major);
    let c = b.at(1.1, 60, 0.0);
    b.click(c);
    near(&b.keys(), &[(60, 0.0), (64, -13.6863), (67, 1.955)]);
}

#[test]
fn what_is_drawn_is_heard_as_it_will_be() {
    let mut b = Bench::with(&[(60, 1.0, 2.0)]);
    let (from, to) = (b.at(1.1, 64, 0.0), b.at(2.5, 64, 0.0));
    b.press(from);
    b.h.hover_at(to);
    b.h.step();
    b.h.step();
    let s = &b.h.state().session;
    assert_eq!(s.auditioning().map(|a| a.pitch), Some(64));
    assert!((s.auditioning_own().tuning_of(64) + 0.136863).abs() < 1e-4);
    b.h.drop_at(to);
    b.h.step();
}

#[test]
fn a_note_dragged_goes_from_ratio_to_ratio_and_along_it_keeps_its_own() {
    let mut b = Bench::with(&[(60, 1.0, 2.0), (64, 1.0, 1.0)]);
    b.h.state_mut().settings.roll_tools.tool = Tool::Cursor;
    // Three rows up it is at 3/2.
    let (e, g) = (b.at(1.5, 64, 0.0), b.at(1.5, 67, 0.0));
    b.drag(e, g, Modifiers::NONE);
    near(&b.keys(), &[(60, 0.0), (67, 1.955)]);
    // Along, where there is still the C, it is what it was.
    let later = b.at(2.0, 67, 0.0);
    b.drag(g, later, Modifiers::NONE);
    near(&b.keys(), &[(60, 0.0), (67, 1.955)]);
    assert_eq!(b.notes()[1].start, beats(1.5));
    // With Shift it is a copy that goes.
    let up = b.at(2.0, 72, 0.0);
    b.drag(later, up, Modifiers::SHIFT);
    near(&b.keys(), &[(60, 0.0), (67, 1.955), (72, 0.0)]);
    b.h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    b.h.step();
    near(&b.keys(), &[(60, 0.0), (67, 1.955)]);
}

#[test]
fn several_notes_are_moved_by_the_same_interval() {
    let mut b = Bench::with(&[(48, 1.0, 2.0), (60, 1.0, 1.0), (67, 1.0, 1.0)]);
    b.h.state_mut().settings.roll_tools.tool = Tool::Cursor;
    let all = b.notes();
    let mut sel = b.h.state().driver.edit.selection.clone();
    all[1..].iter().for_each(|n| sel.add_note(b.clip, n.id));
    b.h.state_mut().dispatch(vec![Intent::cursor(Edit::Selection(sel))]);
    b.h.step();
    // From two octaves over the C to 5/2: both go up by an exact third.
    let (from, to) = (b.at(1.5, 60, 0.0), b.at(1.5, 64, 0.0));
    b.drag(from, to, Modifiers::NONE);
    near(&b.keys(), &[(48, 0.0), (64, -13.6863), (71, -13.6863)]);
}

#[test]
fn a_note_off_its_key_is_taken_hold_of_where_it_is_drawn() {
    let mut b = Bench::with(&[(60, 1.0, 1.0)]);
    b.h.state_mut().settings.roll_tools.tool = Tool::Cursor;
    let (track, clip, note) = (b.track, b.clip, b.notes()[0].id);
    let cmd = NoteCommand::SetTune { track, clip, note, cents: 50.0 };
    b.h.state_mut().dispatch(vec![Intent::Command(vec![cmd.into()])]);
    b.h.step();
    let held = |b: &Bench| b.h.state().driver.edit.selection.note_count();
    let (under, over) = (b.at(1.5, 60, -0.3), b.at(1.5, 61, 0.3));
    b.click(under);
    assert_eq!(held(&b), 0, "it is half a row higher");
    let on = b.at(1.5, 61, -0.3);
    b.click(on);
    assert_eq!(held(&b), 1);
    b.click(over);
    assert_eq!(held(&b), 0);
}

#[test]
fn in_another_tuning_the_rows_are_its_steps_and_a_press_writes_on_a_key() {
    let mut b = Bench::with(&[]);
    b.h.state_mut().settings.roll_tools.hold = Hold::Key;
    b.act("tuning.set", "31");
    let at = b.at(1.1, 70, 0.3);
    b.click(at);
    near(&b.keys(), &[(70, 0.0)]);
    // At ratios the key is the nearest of the 31: ten steps are 387 cents.
    b.h.state_mut().settings.roll_tools.hold = Hold::Ratio;
    let third = b.at(1.1, 80, 0.0);
    b.click(third);
    near(&b.keys(), &[(70, 0.0), (80, 386.3137 - 387.0968)]);
}

#[test]
fn the_strip_has_the_tunings_and_the_ratios() {
    let mut b = Bench::with(&[(60, 1.0, 1.0)]);
    b.h.get_by_label("Tuning").click();
    b.h.run_steps(3);
    b.h.get_by_label_contains("Equal Steps").click();
    b.h.run_steps(3);
    b.h.get_by_label("19 to the octave").click();
    b.h.run_steps(3);
    let tuning = b.h.state().session.document().tuning.clone().expect("it is tuned");
    assert_eq!(tuning.scale.len(), 19);

    let n = b.notes()[0].id;
    let mut sel = b.h.state().driver.edit.selection.clone();
    sel.select_note(b.clip, n);
    b.h.state_mut().dispatch(vec![Intent::cursor(Edit::Selection(sel))]);
    b.h.step();
    b.h.get_by_label("Tuning").click();
    b.h.run_steps(3);
    b.h.get_by_label_contains("Add Notes at a Ratio").click();
    b.h.run_steps(3);
    b.h.get_by_label("3/2   fifth").click();
    b.h.run_steps(3);
    // Eleven of nineteen steps are 694.7 cents.
    near(&b.keys(), &[(60, 0.0), (71, 701.955 - 694.7368)]);
}

/// A chord, a bass note under it, and the next chord.
const TUNE: [(u8, f64, f64); 7] = [
    (48, 0.0, 4.0),
    (60, 0.0, 1.5),
    (64, 0.0, 1.5),
    (67, 0.0, 1.5),
    (60, 1.5, 1.0),
    (65, 1.5, 1.0),
    (69, 1.5, 1.0),
];

fn all_held(b: &mut Bench) {
    b.h.state_mut().dispatch(vec![Intent::act("edit.select-all")]);
    b.h.run_steps(2);
}

#[test]
fn a_note_being_drawn_among_the_ratios() {
    let mut b = Bench::seen(&TUNE);
    all_held(&mut b);
    b.h.state_mut().dispatch(vec![
        Intent::act("note.tune-to-ratios"),
        Intent::cursor(Edit::Selection(Default::default())),
    ]);
    b.h.run_steps(2);
    for _ in 0..3 {
        b.h.get_by_label("Bigger keys").click();
        b.h.run_steps(2);
    }
    b.h.state_mut().settings.roll_tools.limit = 7;
    let (from, to) = (b.at(2.6, 70, -0.2), b.at(3.6, 70, -0.2));
    b.press(from);
    b.h.hover_at(to);
    b.h.run_steps(3);
    b.h.snapshot("tuning-note-drawn-at-a-ratio");
}

#[test]
fn a_song_in_nineteen_steps_with_the_menu_open() {
    let mut b = Bench::seen(&[(60, 0.0, 2.0), (66, 0.0, 2.0), (71, 0.0, 2.0), (78, 1.0, 1.0)]);
    b.act("tuning.set", "19");
    all_held(&mut b);
    b.h.get_by_label("Tuning").click();
    b.h.run_steps(4);
    b.h.snapshot("tuning-nineteen-steps");
}

#[test]
fn a_just_scale_of_seven_with_a_slide_between_its_steps() {
    let mut b = Bench::seen(&[(60, 0.0, 2.0), (62, 2.0, 1.0), (64, 2.0, 1.0)]);
    b.h.state_mut().settings.roll_tools.hold = Hold::Off;
    b.act("tuning.set-steps", "9/8, 5/4, 4/3, 3/2, 5/3, 15/8, 2/1");
    let id = b.notes()[0].id;
    let (track, clip) = (b.track, b.clip);
    let cmd = NoteCommand::SetExpression {
        track,
        clip,
        note: id,
        which: applause_model::note::Expr::Pitch,
        points: vec![
            applause_model::note::ExprPoint::new(beats(1.0), 0.0),
            applause_model::note::ExprPoint::new(beats(2.0), 2.0391),
        ],
    };
    b.h.state_mut().dispatch(vec![Intent::Command(vec![cmd.into()])]);
    b.h.run_steps(3);
    b.h.snapshot("tuning-just-scale-of-seven");
}
