//! **One frame by its harmonics**: how loud each is over the row, and where in
//! its turn it begins under it. Both are drawn across.
//!
//! How loud is in decibels, sixty of them, with nothing at all at the bottom.
//! Where it begins is a half turn either way, with a sine in the middle.

use applause_session::wavetable::own::waves::{fit, from_harmonics, from_polar, polar};
use applause_session::wavetable::own::Own;
use egui::epaint::Mesh;
use egui::{pos2, vec2, Align, Align2, CursorIcon, Rect, Sense, Shape, Ui};

use super::super::super::controls::small;
use super::super::super::desk::Desk;
use super::super::super::places::row;
use super::super::super::plot;
use super::super::State as Whole;
use super::{send, Open, Stroke};
use crate::{a11y, theme};

/// How many are shown.
const MANY: [usize; 4] = [32, 64, 128, 256];
const NAMES: [&str; 4] = ["32", "64", "128", "256"];
const DEEP: f32 = 60.0;

/// How far up a bar is for how loud it is, and back.
fn height(level: f32) -> f32 {
    (1.0 + 20.0 * level.max(1e-6).log10() / DEEP).clamp(0.0, 1.0)
}
fn level(height: f32) -> f32 {
    match height > 0.01 {
        true => 10f32.powf((height.min(1.0) - 1.0) * DEEP / 20.0),
        false => 0.0,
    }
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    own: &Own,
    open: &Open,
    state: &mut Whole,
) {
    let line = rect.with_max_y(rect.min.y + 18.0);
    let hint = "Harmonics: how loud each is, and under that where it begins";
    let at = line.left_center() + vec2(2.0, 0.0);
    small(
        ui.painter(),
        at,
        Align2::LEFT_CENTER,
        hint,
        theme::text_dim(),
    );
    row(ui, line, Align::Max, |ui| {
        super::super::super::places::tabs(
            desk,
            ui,
            "Harmonics shown:",
            &NAMES,
            &mut state.editor.many,
        );
    });
    let y = rect.min.y + 21.0;
    let deep = rect.max.y - 38.0;
    let levels = Rect::from_min_max(pos2(rect.min.x, y), pos2(rect.max.x, deep - 3.0));
    let phases = Rect::from_min_max(pos2(rect.min.x, deep), rect.max);
    for (rect, loud) in [(levels, true), (phases, false)] {
        one(desk, ui, rect, loud, own, open, state);
    }
}

fn one(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    loud: bool,
    own: &Own,
    open: &Open,
    state: &mut Whole,
) {
    let name = if loud {
        "Harmonic levels"
    } else {
        "Harmonic phases"
    };
    let resp = ui.interact(rect, desk.id_of(name), Sense::click_and_drag());
    a11y::button(&resp, name);
    let many = MANY[state.editor.many];
    let editor = &mut state.editor;
    if let Some(at) = resp.interact_pointer_pos() {
        let x = ((at.x - rect.min.x) / rect.width().max(1.0)).clamp(0.0, 0.9999);
        let y = ((rect.max.y - at.y) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let at = (x, y);
        if resp.drag_started() || resp.clicked() || editor.stroke.is_none() {
            editor.stroke = Some(Stroke::new(open, at));
        }
        if let Some(stroke) = &mut editor.stroke {
            across(stroke, many, loud, at);
            stroke.last = at;
            stroke.waiting = true;
        }
    }
    let ends = resp.drag_stopped() || resp.clicked();
    let p = ui.painter_at(rect);
    plot::sink(&p, rect);
    let partials = editor
        .stroke
        .as_ref()
        .map_or(&open.partials, |s| &s.partials);
    let wide = rect.width() / many as f32;
    let gap = if wide > 5.0 { 1.0 } else { 0.4 };
    let mut mesh = Mesh::default();
    let over = resp
        .hover_pos()
        .map(|at| ((at.x - rect.min.x) / wide) as usize);
    let middle = rect.center().y;
    for k in 0..many {
        let (l, phase) = polar(partials.get(k).copied().unwrap_or([0.0; 2]));
        let x = rect.min.x + k as f32 * wide;
        let much = match (over == Some(k), loud) {
            (true, _) => 1.0,
            (_, true) => 0.75,
            // A phase of what is hardly there is not worth looking at.
            _ => 0.2 + 0.55 * height(l),
        };
        let (a, b) = match loud {
            true => (rect.max.y - height(l) * rect.height(), rect.max.y),
            false if height(l) == 0.0 => continue,
            false => {
                let y = middle - phase.clamp(-1.0, 1.0) * 0.5 * rect.height();
                (y.min(middle - 0.5), y.max(middle + 0.5))
            }
        };
        let bar = Rect::from_x_y_ranges(x + gap..=x + wide - gap, a..=b);
        mesh.add_colored_rect(bar, desk.accent.gamma_multiply(much));
    }
    p.add(Shape::mesh(mesh));
    if let Some(k) = over.filter(|k| *k < many) {
        let (l, phase) = polar(partials.get(k).copied().unwrap_or([0.0; 2]));
        let text = match loud {
            true if l < 1e-3 => format!("{}: silent", k + 1),
            true => format!("{}: {:.1} dB", k + 1, 20.0 * l.log10()),
            false => format!("{}: {:+.0}°", k + 1, phase * 180.0),
        };
        let at = rect.right_top() + vec2(-6.0, 9.0);
        small(&p, at, Align2::RIGHT_CENTER, &text, theme::text());
    }
    plot::rim(&p, rect);
    if resp.dragged() || ends {
        send(desk, ui, own, state, ends);
    }
    resp.on_hover_cursor(CursorIcon::Crosshair);
}

/// Every bar from where the pointer was to where it is.
fn across(stroke: &mut Stroke, many: usize, loud: bool, at: (f32, f32)) {
    let of = |x: f32| ((x * many as f32) as usize).min(many - 1);
    let (first, last) = (of(stroke.last.0), of(at.0));
    let (from, to) = (stroke.last.1, at.1);
    if stroke.partials.len() < many {
        stroke.partials.resize(many, [0.0; 2]);
    }
    for k in first.min(last)..=first.max(last) {
        let part = match last == first {
            true => 1.0,
            false => (k as f32 - first as f32) / (last as f32 - first as f32),
        };
        let y = from + (to - from) * part;
        let (l, phase) = polar(stroke.partials[k]);
        stroke.partials[k] = match loud {
            true => from_polar(level(y), if l > 0.0 { phase } else { 0.0 }),
            // Near the middle it is in the middle.
            false if (y - 0.5).abs() < 0.04 => from_polar(l, 0.0),
            false => from_polar(l, 2.0 * y - 1.0),
        };
    }
    stroke.wave = from_harmonics(&stroke.partials);
    fit(&mut stroke.wave);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_is_as_high_as_it_was_drawn() {
        for h in [0.05, 0.3, 0.9, 1.0] {
            assert!((height(level(h)) - h).abs() < 1e-4);
        }
        assert_eq!(level(0.0), 0.0);
        assert_eq!(height(0.0), 0.0);
    }
}
