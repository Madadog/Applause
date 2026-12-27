//! **One frame, to draw in**: freely, with straight lines, or in steps; ruled
//! along and up if one likes, and then what is drawn keeps to the rules.

use applause_session::wavetable::own::{waves, Own, LONG};
use egui::{pos2, Align, CursorIcon, Pos2, Rect, Sense, Stroke as Line, Ui};

use super::super::super::desk::Desk;
use super::super::super::places::row;
use super::super::super::{controls, plot, retro};
use super::super::State as Whole;
use super::{send, Open, State, Stroke};
use crate::{a11y, theme};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Free,
    Line,
    Steps,
}

const TOOLS: [(Tool, &str, &str); 3] = [
    (Tool::Free, "Freehand", "Draw freely"),
    (Tool::Line, "Lines", "Draw straight lines"),
    (Tool::Steps, "Steps", "Draw in steps"),
];

/// Into how many parts it can be ruled; the first is not at all.
const ACROSS: [usize; 7] = [0, 4, 8, 12, 16, 32, 64];
const UP: [usize; 6] = [0, 4, 8, 12, 16, 32];

/// The least and the most a wave is, with some room over it.
const MOST: f32 = 1.08;

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    own: &Own,
    open: &Open,
    state: &mut Whole,
) {
    let line = rect.with_max_y(rect.min.y + 20.0);
    tools(desk, ui, line, open, &mut state.editor);
    let rect = Rect::from_min_max(pos2(rect.min.x, line.max.y + 3.0), rect.max);
    let id = desk.id_of("frame");
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    a11y::button(&resp, "The frame, to draw in");
    let editor = &mut state.editor;
    let (across, up) = (ACROSS[editor.across], UP[editor.up]);
    if let Some(at) = resp.interact_pointer_pos() {
        let at = from(rect, at);
        if resp.drag_started() || resp.clicked() || editor.stroke.is_none() {
            editor.stroke = Some(Stroke::new(open, at));
        }
        if let Some(stroke) = &mut editor.stroke {
            draw(stroke, editor.tool, (across, up), at);
            stroke.last = at;
            stroke.waiting = true;
        }
    }
    let ends = resp.drag_stopped() || resp.clicked();
    let well = ui.painter_at(rect);
    plot::sink(&well, rect);
    let parts = if across == 0 { 4 } else { across };
    for k in 1..parts {
        let x = rect.min.x + rect.width() * k as f32 / parts as f32;
        well.vline(x, rect.y_range(), plot::rule());
    }
    let levels = if up == 0 { 4 } else { up };
    for k in 0..=levels {
        let y = to(rect, 0.0, 2.0 * k as f32 / levels as f32 - 1.0).y;
        well.hline(rect.x_range(), y, plot::rule());
    }
    let nought = to(rect, 0.0, 0.0).y;
    well.hline(rect.x_range(), nought, Line::new(1.0, theme::grid_bar()));
    // In its harmonics it may be changing just now too.
    let wave = editor.stroke.as_ref().map_or(&open.wave, |s| &s.wave);
    let made = editor.stroke.is_some() || open.table.key_at(open.at).is_some();
    let ink = desk.accent.gamma_multiply(if made { 1.0 } else { 0.65 });
    let line: Vec<Pos2> = (0..=LONG / 2)
        .map(|k| {
            let k = 2 * k;
            to(rect, k as f32 / LONG as f32, wave[k % LONG])
        })
        .collect();
    let mut mesh = egui::epaint::Mesh::default();
    let area = line
        .iter()
        .map(|at| (at.x, at.y.min(nought), at.y.max(nought)));
    crate::visualiser::plot::ribbon(&mut mesh, area, ink.gamma_multiply(0.12));
    well.add(egui::Shape::mesh(mesh));
    plot::fine_line(&well, line, Line::new(1.8, ink));
    plot::rim(&well, rect);
    if resp.dragged() || ends {
        send(desk, ui, own, state, ends);
    }
    resp.on_hover_cursor(CursorIcon::Crosshair);
}

/// Where a place in the wave is, 0 to 1 along and −1 to 1 up; and back.
fn to(rect: Rect, x: f32, y: f32) -> Pos2 {
    pos2(
        rect.min.x + x * rect.width(),
        rect.center().y - y / MOST * 0.5 * rect.height(),
    )
}
fn from(rect: Rect, at: Pos2) -> (f32, f32) {
    let x = (at.x - rect.min.x) / rect.width().max(1.0);
    let y = (rect.center().y - at.y) / (0.5 * rect.height()).max(1.0) * MOST;
    (x.clamp(0.0, 1.0), y.clamp(-1.0, 1.0))
}

/// The next of the rules.
fn ruled((x, y): (f32, f32), (across, up): (usize, usize)) -> (f32, f32) {
    let near = |v: f32, n: usize| match n {
        0 => v,
        n => (v * n as f32).round() / n as f32,
    };
    (near(x, across), 2.0 * near(0.5 + 0.5 * y, up) - 1.0)
}

/// From where the pointer was to where it is.
fn draw(stroke: &mut Stroke, tool: Tool, rules: (usize, usize), at: (f32, f32)) {
    match tool {
        Tool::Free => {
            let (a, b) = (ruled(stroke.last, rules), ruled(at, rules));
            waves::line(&mut stroke.wave, a, b);
        }
        Tool::Line => {
            stroke.wave.clone_from(&stroke.was);
            let (a, b) = (ruled(stroke.began, rules), ruled(at, rules));
            waves::line(&mut stroke.wave, a, b);
        }
        Tool::Steps => {
            let n = if rules.0 == 0 { 16 } else { rules.0 };
            let of = |x: f32| ((x * n as f32) as usize).min(n - 1);
            let (a, b) = (of(stroke.last.0), of(at.0));
            let (_, y) = ruled(at, rules);
            let place = |k: usize| k * LONG / n;
            let held = place(a.min(b))..place(a.max(b) + 1);
            stroke.wave[held].fill(y);
        }
    }
    stroke.partials = waves::harmonics(&stroke.wave);
}

fn tools(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, open: &Open, state: &mut State) {
    row(ui, rect, Align::Min, |ui| {
        for (tool, name, said) in TOOLS {
            let id = desk.id_of(("tool", name));
            if desk.press(ui, id, name, said, state.tool == tool).clicked() {
                state.tool = tool;
            }
        }
        ui.add_space(6.0);
        rules(desk, ui, "along", &ACROSS, &mut state.across);
        rules(desk, ui, "up", &UP, &mut state.up);
        ui.add_space(6.0);
        let made = open.table.key_at(open.at).is_some();
        let text = match (open.from.1.is_some(), made) {
            (false, _) => "Draw in it, and it is yours",
            (true, true) => "",
            (true, false) => "Between two that were made: draw, and it is one too",
        };
        let text = egui::RichText::new(text).size(controls::NAME);
        ui.label(text.color(theme::text_dim()));
    });
}

fn rules(desk: &Desk<'_, '_>, ui: &mut Ui, name: &str, all: &[usize], is: &mut usize) {
    let said = |k: usize| match all[k] {
        0 => "free".to_owned(),
        n => format!("in {n}"),
    };
    let label = egui::RichText::new(name).size(controls::NAME);
    ui.label(label.color(theme::text_dim()));
    let now = said(*is);
    let list = egui::ComboBox::from_id_salt(desk.id_of(("rules", name)))
        .selected_text(egui::RichText::new(&now).size(controls::VALUE))
        .width(46.0)
        .show_ui(ui, |ui| {
            for k in 0..all.len() {
                ui.selectable_value(is, k, said(k));
            }
        });
    retro::named(&list.response, &format!("Ruled {name}"), &now);
}
