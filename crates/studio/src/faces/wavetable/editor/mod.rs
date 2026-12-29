//! **Where a table is drawn**: one frame large, to draw in by hand or by its
//! harmonics; the whole of it beside that, and along the bottom frame by frame.
//!
//! | | |
//! |---|---|
//! | [`wave`] | the frame, drawn freely, with lines or in steps |
//! | [`bars`] | the same by its harmonics: how loud each is, and where it begins |
//! | [`strip`] | all the frames, which are picked, moved and made here |
//! | [`tools`] | what is done to a frame or to all of them at once, and formulas |
//!
//! One of the tables the synth comes with is shown like one of one's own; with
//! the first stroke in it there is a copy of it, which the oscillator plays from
//! then on.
//!
//! A stroke is heard while it is made. A big table takes a while to write down,
//! so it is not written for every frame of the screen ([`Stroke`]).

mod bars;
mod strip;
mod tools;
mod wave;

use std::sync::Arc;

use applause_edit::action::{Picking, Request};
use applause_session::parts::bank::Partials;
use applause_session::samples::{is_recording, ENDINGS};
use applause_session::wavetable::own::recording::How;
use applause_session::wavetable::own::{waves, Own, Table, Wave};
use applause_session::wavetable::params::{knob, osc, Module, OSCS, X};
use applause_session::wavetable::{shown, tables, told};
use egui::{pos2, vec2, Align, Rect, Stroke as Line, Ui};

use super::super::desk::Desk;
use super::super::places::{list, panel, row, split, GAP};
use super::{stack, State as Whole};
use crate::intent::Intent;
use crate::{a11y, drops, theme};

/// What the editor remembers.
#[derive(Default)]
pub struct State {
    /// The oscillator whose table it is.
    pub osc: usize,
    /// The frame that is drawn in.
    frame: usize,
    tool: wave::Tool,
    /// By what the drawing is ruled, along and up.
    across: usize,
    up: usize,
    /// Which of the numbers of harmonics that can be shown.
    many: usize,
    /// Whether a tool is for every frame.
    all: bool,
    formula: String,
    trouble: Option<String>,
    /// A name that is being typed.
    name: Option<String>,
    open: Option<Open>,
    stroke: Option<Stroke>,
    waves: stack::Waves,
    thumbs: strip::Thumbs,
}

/// The table that is shown, and what the frame in it is made of.
#[derive(Clone)]
struct Open {
    /// Its number, and it if it is somebody's own.
    from: (usize, Option<Arc<Table>>),
    table: Arc<Table>,
    at: usize,
    wave: Vec<f32>,
    partials: Partials,
}

impl Open {
    fn same(&self, from: &(usize, Option<Arc<Table>>), at: usize) -> bool {
        let table = match (&self.from.1, &from.1) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        table && self.from.0 == from.0 && self.at == at
    }
}

/// A stroke that is being made: in the frame, or in its harmonics.
struct Stroke {
    /// The table as it was, and which frame it is in.
    table: Table,
    at: usize,
    /// What the frame is by now.
    wave: Vec<f32>,
    partials: Partials,
    /// Where it began, and where the pointer was a moment ago.
    began: (f32, f32),
    last: (f32, f32),
    /// The frame as it was.
    was: Vec<f32>,
    /// Whether it has been sent at all, when last, and whether there is
    /// something that has not.
    opened: bool,
    sent: f64,
    waiting: bool,
}

/// The seconds between one time a stroke is sent and the next.
const APART: f64 = 0.06;

impl Stroke {
    fn new(open: &Open, at: (f32, f32)) -> Self {
        Self {
            table: (*open.table).clone(),
            at: open.at,
            wave: open.wave.clone(),
            partials: open.partials.clone(),
            began: at,
            last: at,
            was: open.wave.clone(),
            opened: false,
            sent: f64::NEG_INFINITY,
            waiting: false,
        }
    }
}

/// How high the parts are.
const TOP: f32 = 24.0;
const WAVE: f32 = 206.0;
const BARS: f32 = 142.0;
/// What is beside the drawings.
const BESIDE: f32 = 264.0;

#[allow(clippy::too_many_arguments)]
pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    now: Option<&[f32]>,
    own: &Own,
    state: &mut Whole,
) {
    state.editor.osc = state.editor.osc.min(OSCS - 1);
    let open = opened(desk, own, &mut state.editor);
    let whole = panel(ui, rect, "");
    let whole = Rect::from_min_max(pos2(whole.min.x, rect.min.y + 6.0), whole.max);
    let part = |y: f32, high: f32| {
        Rect::from_min_size(whole.min + vec2(0.0, y), vec2(whole.width(), high))
    };
    top(desk, ui, part(0.0, TOP - 4.0), own, &open, state);
    let [left, right] = split(part(TOP, WAVE), [whole.width() - BESIDE - GAP, 0.0]);
    wave::show(desk, ui, left, own, &open, state);
    dropped(desk, ui, left, state.editor.osc);
    let [picture, buttons] = halves(right, 112.0);
    table_picture(desk, ui, picture, &open, state);
    tools::show(desk, ui, buttons, own, &open, state);
    let [left, right] = split(
        part(TOP + WAVE + GAP, BARS),
        [whole.width() - BESIDE - GAP, 0.0],
    );
    bars::show(desk, ui, left, own, &open, state);
    tools::formula(desk, ui, right, own, &open, state);
    let y = TOP + WAVE + BARS + 2.0 * GAP;
    let n = state.editor.osc;
    let has_table = Module::at(desk.value(osc(n, knob::MODULE))).has_table();
    let heard = now.filter(|_| has_table).map(|r| r[told::OWN + X * n]);
    let low = part(y, whole.height() - y);
    strip::show(desk, ui, low, own, &open, heard, state);
}

fn halves(rect: Rect, high: f32) -> [Rect; 2] {
    let y = rect.min.y + high;
    [
        rect.with_max_y(y),
        Rect::from_min_max(pos2(rect.min.x, y + GAP), rect.max),
    ]
}

/// The table the oscillator has, as one that could be drawn in.
fn opened(desk: &Desk<'_, '_>, own: &Own, state: &mut State) -> Open {
    let n = tables::at(desk.value(osc(state.osc, knob::TABLE)));
    let mine = match shown::Table::of(own, state.osc, n as f32) {
        shown::Table::Own(table) => Some(table),
        shown::Table::Built(_) => None,
    };
    let from = (n, mine);
    let long = match (&from.1, &state.open) {
        (Some(table), _) => table.long,
        (None, Some(open)) if open.same(&from, open.at) => open.table.long,
        _ => usize::MAX,
    };
    state.frame = state.frame.min(long - 1);
    let same = state.open.as_ref();
    if let Some(open) = same.filter(|o| o.same(&from, state.frame)) {
        return open.clone();
    }
    let table = match (&from.1, &state.open) {
        (Some(table), _) => Arc::clone(table),
        (None, Some(open)) if open.same(&from, open.at) => Arc::clone(&open.table),
        _ => Arc::new(Table::from_built_in(n)),
    };
    state.frame = state.frame.min(table.long - 1);
    let wave = table.wave(state.frame);
    let open = Open {
        partials: waves::harmonics(&wave),
        at: state.frame,
        from,
        table,
        wave,
    };
    state.open = Some(open.clone());
    open
}

/// The command that gives the oscillator this table, as one thing to undo.
fn given(desk: &Desk<'_, '_>, own: &Own, state: &mut Whole, table: Table) -> Intent {
    let n = state.editor.osc;
    let mut new = own.clone();
    new.tables[n] = Some(Arc::new(table));
    let mut turned = vec![(osc(n, knob::TABLE), tables::OWN as f32)];
    if !Module::at(desk.value(osc(n, knob::MODULE))).has_table() {
        turned.push((osc(n, knob::MODULE), Module::Table as usize as f32));
    }
    Intent::Command(vec![state.kept.put(desk, new, &turned)])
}

/// Do something to the table, once.
fn once(
    desk: &mut Desk<'_, '_>,
    own: &Own,
    open: &Open,
    state: &mut Whole,
    what: impl FnOnce(&mut Table),
) {
    let mut table = (*open.table).clone();
    what(&mut table);
    table.mend();
    if table != *open.table {
        let intent = given(desk, own, state, table);
        desk.out.push(intent);
    }
}

/// Send what a stroke has made so far, if it is time to, or at its end.
fn send(desk: &mut Desk<'_, '_>, ui: &Ui, own: &Own, state: &mut Whole, end: bool) {
    let now = ui.input(|i| i.time);
    let Some(stroke) = &mut state.editor.stroke else {
        return;
    };
    if stroke.waiting && (end || now - stroke.sent >= APART) {
        let mut table = stroke.table.clone();
        table.set(stroke.at, Wave::of(&stroke.wave));
        let first = !std::mem::replace(&mut stroke.opened, true);
        (stroke.waiting, stroke.sent) = (false, now);
        let intent = given(desk, own, state, table);
        desk.out.push(match (first, intent) {
            (false, Intent::Command(all)) => Intent::Amend(all),
            (_, intent) => intent,
        });
    }
    if end {
        state.editor.stroke = None;
    }
}

// -- the row at the top --

fn top(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    own: &Own,
    open: &Open,
    state: &mut Whole,
) {
    let n = state.editor.osc;
    row(ui, rect, Align::Min, |ui| {
        let names = ["1", "2", "3"];
        super::super::places::tabs(
            desk,
            ui,
            "Table of oscillator",
            &names,
            &mut state.editor.osc,
        );
        ui.add_space(6.0);
        list(desk, ui, osc(n, knob::TABLE), "", 150.0);
        if open.from.1.is_some() {
            name(desk, ui, own, open, state);
        }
        let m = Module::at(desk.value(osc(n, knob::MODULE)));
        if !m.has_table() {
            let text = format!("Oscillator {} plays this once you draw in it", n + 1);
            let text = egui::RichText::new(text).size(super::super::controls::NAME);
            ui.label(text.color(theme::text_dim()));
        }
    });
    row(ui, rect, Align::Max, |ui| {
        let processor = desk.instance.id;
        let save = desk.press(ui, desk.id_of("save"), "Export", "Export the table", false);
        if save.clicked() {
            desk.out.push(Intent::AskWithFile {
                request: Request::SaveTable {
                    processor,
                    which: n,
                    path: Default::default(),
                },
                title: "Export the Table",
                picking: Picking::save("Export", &["wav"]),
            });
        }
        save.on_hover_text("As a WAV of 2048 samples to a frame, which other programs read too");
        let load = desk.press(ui, desk.id_of("load"), "Import", "Import a table", false);
        let mut how = None;
        egui::Popup::menu(&load).show(|ui| {
            let mut one = |ui: &mut Ui, text: &str, what: How| {
                if ui.button(text).clicked() {
                    how = Some(what);
                    ui.close();
                }
            };
            one(ui, "As the file is", How::Best);
            ui.menu_button("Cut into frames of", |ui| {
                for size in [256, 512, 1024, 2048, 4096] {
                    one(ui, &format!("{size} samples"), How::Fixed(size));
                }
            });
            ui.menu_button("Cut by its pitch into", |ui| {
                for many in [16, 32, 64, 128, 256] {
                    one(ui, &format!("{many} frames"), How::Pitch(many));
                }
            });
        });
        if let Some(how) = how {
            desk.out.push(Intent::AskWithFile {
                request: Request::LoadTable {
                    processor,
                    which: n,
                    how,
                    path: Default::default(),
                },
                title: "Import a Table",
                picking: Picking::open("Import", &ENDINGS),
            });
        }
        load.on_hover_text("A table from another program, or any recording that has a pitch. Or drop one on the drawing");
        let m = Module::at(desk.value(osc(n, knob::MODULE)));
        if !matches!(m, Module::Noise | Module::Cloud) {
            from_the_sound(desk, ui, own, state);
        }
    });
}

/// A table of whatever the oscillator plays, in the place of what it plays that with.
fn from_the_sound(desk: &mut Desk<'_, '_>, ui: &mut Ui, own: &Own, state: &mut Whole) {
    let n = state.editor.osc;
    let id = desk.id_of("bake");
    let said = "Make a table of the sound";
    let resp = desk.press(ui, id, "From the sound", said, false);
    if resp.clicked() {
        let made = shown::baked(n, &|id| desk.value(id), own);
        if let Some((table, sets)) = made {
            let mut new = own.clone();
            new.tables[n] = Some(Arc::new(table));
            let command = state.kept.put(desk, new, &sets);
            desk.out.push(Intent::Command(vec![command]));
        }
    }
    resp.on_hover_text(
        "Make a table of what this oscillator plays, warps and all, and play that: \
         its warps are free again for something else. What other oscillators push it with is not in it",
    );
}

/// What it is called.
fn name(desk: &mut Desk<'_, '_>, ui: &mut Ui, own: &Own, open: &Open, state: &mut Whole) {
    let mut text = state.editor.name.clone().unwrap_or(open.table.name.clone());
    let field = egui::TextEdit::singleline(&mut text)
        .char_limit(60)
        .desired_width(150.0)
        .font(egui::FontId::proportional(super::super::controls::VALUE));
    let resp = ui.add(field);
    a11y::text(&resp, "Name of the table".into(), &text);
    if resp.has_focus() {
        state.editor.name = Some(text);
    } else if let Some(text) = state.editor.name.take() {
        let text = text.trim().to_owned();
        if !text.is_empty() {
            once(desk, own, open, state, |t| t.name = text);
        }
    }
}

/// A recording let go of over a drawing or an oscillator becomes its table.
pub fn dropped(desk: &mut Desk<'_, '_>, ui: &Ui, rect: Rect, which: usize) {
    let Some(over) = drops::target(ui, rect, &is_recording) else {
        return;
    };
    let line = Line::new(2.0, desk.accent);
    ui.painter()
        .rect_stroke(rect, 4.0, line, egui::StrokeKind::Inside);
    if let (true, Some(path)) = (over.dropped, over.paths.into_iter().next()) {
        desk.out.push(Intent::Ask(Request::LoadTable {
            processor: desk.instance.id,
            which,
            how: How::Best,
            path,
        }));
    }
}

/// The whole of it, leaning back; a click or a drag in it picks a frame.
fn table_picture(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, open: &Open, state: &mut Whole) {
    use super::super::plot;
    let editor = &mut state.editor;
    let resp = ui.interact(
        rect,
        desk.id_of("whole table"),
        egui::Sense::click_and_drag(),
    );
    a11y::button(&resp, "The whole table");
    let well = ui.painter_at(rect);
    plot::sink(&well, rect);
    let tilt = stack::Tilt::new(rect);
    editor
        .waves
        .of_table(&shown::Table::Own(Arc::clone(&open.table)));
    tilt.draw(&well, &editor.waves, theme::text_dim());
    let last = (open.table.long - 1).max(1) as f32;
    let step = open.wave.len() / shown::POINTS;
    let thin: Vec<f32> = open.wave.iter().step_by(step).copied().collect();
    let line = tilt.line(open.at as f32 / last, &thin);
    plot::fine_line(&well, line, Line::new(1.8, desk.accent));
    plot::rim(&well, rect);
    if let Some(at) = resp
        .interact_pointer_pos()
        .filter(|_| editor.stroke.is_none())
    {
        editor.frame = (tilt.back(at) * last).round() as usize;
    }
    resp.on_hover_text("Click a frame to draw in it");
}
