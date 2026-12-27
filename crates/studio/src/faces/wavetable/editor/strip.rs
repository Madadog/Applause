//! **All the frames in a row**: click one to draw in it, drag it to where it is
//! to be. Those that were made are bright; the others are what comes between
//! them.

use std::sync::Arc;

use applause_session::wavetable::own::{waves, Between, Own, Table, FRAMES, LONG};
use applause_session::wavetable::params::{knob, osc};
use egui::epaint::Mesh;
use egui::{pos2, vec2, Align, Align2, CursorIcon, Rect, Sense, Shape, Stroke as Line};
use egui::{StrokeKind, Ui};

use super::super::super::controls::{small, NAME, VALUE};
use super::super::super::desk::Desk;
use super::super::super::places::row;
use super::super::super::plot;
use super::super::stack::thread;
use super::super::State as Whole;
use super::{once, Open};
use crate::{a11y, theme};

/// A frame narrower than this is drawn as a bar.
const NARROW: f32 = 13.0;
/// And none is wider.
const WIDEST: f32 = 64.0;
/// The points of a little wave.
const POINTS: usize = 64;

/// The little waves, and which table they are of.
#[derive(Default)]
pub struct Thumbs {
    of: Option<Arc<Table>>,
    all: Vec<Vec<f32>>,
}

impl Thumbs {
    fn see(&mut self, table: &Arc<Table>, narrow: bool) {
        if self.of.as_ref().is_some_and(|t| Arc::ptr_eq(t, table)) {
            return;
        }
        let thin = |wave: &[f32]| -> Vec<f32> {
            match narrow {
                true => vec![waves::highest(wave)],
                false => (0..=POINTS)
                    .map(|k| wave[k * LONG / POINTS % LONG])
                    .collect(),
            }
        };
        let mut all: Vec<Vec<f32>> = Vec::with_capacity(table.long);
        for at in 0..table.long {
            // Of very many only those that were made are looked at.
            let last = all.last().cloned();
            all.push(match (narrow, table.key_at(at), last) {
                (true, None, Some(last)) => last,
                _ => thin(&table.wave(at)),
            });
        }
        self.all = all;
        self.of = Some(Arc::clone(table));
    }
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    own: &Own,
    open: &Open,
    heard: Option<f32>,
    state: &mut Whole,
) {
    let line = rect.with_max_y(rect.min.y + 20.0);
    buttons(desk, ui, line, own, open, state);
    let rect = Rect::from_min_max(pos2(rect.min.x, line.max.y + 3.0), rect.max);
    let table = &open.table;
    let wide = (rect.width() / table.long as f32).min(WIDEST);
    let narrow = wide < NARROW;
    let editor = &mut state.editor;
    editor.thumbs.see(table, narrow);
    let resp = ui.interact(rect, desk.id_of("frames"), Sense::click_and_drag());
    a11y::slider(&resp, "Frame", editor.frame as f64 + 1.0);
    let well = ui.painter_at(rect);
    plot::sink(&well, rect);
    let of = |x: f32| (((x - rect.min.x) / wide).max(0.0) as usize).min(table.long - 1);
    let cell = |k: usize| {
        let left = rect.min.x + k as f32 * wide;
        Rect::from_x_y_ranges(left..=left + wide, rect.y_range())
    };
    let mut mesh = Mesh::default();
    for (k, thumb) in editor.thumbs.all.iter().enumerate() {
        let cell = cell(k);
        let made = table.key_at(k).is_some();
        let much = if made { 0.95 } else { 0.35 };
        let ink = match k == editor.frame {
            true => desk.accent,
            false => theme::text_dim().gamma_multiply(much),
        };
        if k == editor.frame {
            mesh.add_colored_rect(cell, desk.accent.gamma_multiply(0.15));
        }
        if narrow {
            let high = 0.42 * rect.height() * thumb[0];
            let gap = 0.12 * wide;
            let bar = Rect::from_x_y_ranges(
                cell.min.x + gap..=cell.max.x - gap,
                rect.center().y - high..=rect.center().y + high,
            );
            mesh.add_colored_rect(bar, ink);
            continue;
        }
        let inner = cell.shrink2(vec2(2.5, 5.0));
        let line: Vec<_> = thumb
            .iter()
            .enumerate()
            .map(|(k, y)| {
                let x = inner.min.x + inner.width() * k as f32 / POINTS as f32;
                pos2(x, inner.center().y - 0.5 * inner.height() * y)
            })
            .collect();
        thread(&mut mesh, &line, 1.1, ink);
        let edge = cell.max.x - 0.5;
        let line = Rect::from_x_y_ranges(edge..=edge + 1.0, rect.y_range());
        mesh.add_colored_rect(line, theme::grid());
    }
    well.add(Shape::mesh(mesh));
    let here = cell(editor.frame);
    let line = Line::new(1.2, desk.accent);
    well.rect_stroke(here, 1.0, line, StrokeKind::Inside);
    if let Some(at) = heard {
        // Where the note that is sounding is.
        let x = rect.min.x + wide * (0.5 + at.clamp(0.0, 1.0) * (table.long - 1) as f32);
        let line = Line::new(1.5, theme::text());
        well.vline(x, rect.y_range(), line);
    }
    plot::rim(&well, rect);

    let began = ui.input(|i| i.pointer.press_origin()).map(|at| of(at.x));
    let at = resp.interact_pointer_pos().map(|at| of(at.x));
    let mut moved = None;
    if let (Some(from), Some(to)) = (began.filter(|_| resp.dragged()), at) {
        if from != to {
            let side = cell(to);
            let x = if to > from { side.max.x } else { side.min.x };
            well.vline(x, rect.y_range(), Line::new(2.5, theme::text()));
        }
        ui.data_mut(|d| d.insert_temp(resp.id, (from, to)));
    } else if resp.drag_stopped() {
        moved = ui.data_mut(|d| d.remove_temp::<(usize, usize)>(resp.id));
    } else if let Some(at) = at {
        editor.frame = at;
    }
    if let Some((from, to)) = moved {
        editor.frame = to;
        if from != to {
            once(desk, own, open, state, |t| {
                t.shift(from, to);
            });
        }
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Click a frame to draw in it; drag it to move it");
}

/// What is done to the row.
fn buttons(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    own: &Own,
    open: &Open,
    state: &mut Whole,
) {
    let at = open.at;
    let table = &open.table;
    row(ui, rect, Align::Min, |ui| {
        let text = format!("Frame {} of {}", at + 1, table.long);
        let (name, _) = ui.allocate_exact_size(vec2(92.0, 16.0), Sense::hover());
        let ink = theme::text();
        small(
            ui.painter(),
            name.left_center(),
            Align2::LEFT_CENTER,
            &text,
            ink,
        );
        let press = |ui: &mut Ui, text: &str, said: &str, about: &str| {
            let resp = desk.press(ui, desk.id_of(("frame", text)), text, said, false);
            let clicked = resp.clicked();
            resp.on_hover_text(about);
            clicked
        };
        let add = press(ui, "Add", "Add a frame", "Another like this one, after it");
        let delete = press(
            ui,
            "Delete",
            "Delete the frame",
            "And those after it move up",
        );
        let free = press(
            ui,
            "Let go",
            "Let go of the frame",
            "It is what comes between those that were made, and no longer one of them",
        );
        let hear = press(
            ui,
            "Hear it",
            "Hear the frame",
            "Turn the oscillator's position to this frame",
        );
        if add && table.long < FRAMES {
            state.editor.frame = at + 1;
            once(desk, own, open, state, |t| {
                t.insert(at, None);
            });
        }
        if delete {
            once(desk, own, open, state, |t| {
                t.remove(at);
            });
        }
        if free {
            once(desk, own, open, state, |t| {
                t.free(at);
            });
        }
        if hear {
            let last = (table.long - 1).max(1) as f32;
            desk.set(&[(osc(state.editor.osc, knob::POSITION), at as f32 / last)]);
        }
    });
    row(ui, rect, Align::Max, |ui| {
        lengths(desk, ui, own, open, state);
        ui.add_space(6.0);
        for (k, how) in Between::ALL.into_iter().enumerate().rev() {
            let name = Between::NAMES[k];
            let said = format!("Between frames: {name}");
            let id = desk.id_of(("between", k));
            if desk
                .press(ui, id, name, &said, table.between == how)
                .clicked()
            {
                once(desk, own, open, state, |t| t.between = how);
            }
        }
        let text = egui::RichText::new("What comes between").size(NAME);
        ui.label(text.color(theme::text_dim()));
    });
}

/// How many frames there are.
fn lengths(desk: &mut Desk<'_, '_>, ui: &mut Ui, own: &Own, open: &Open, state: &mut Whole) {
    const LENGTHS: [usize; 11] = [1, 2, 3, 4, 8, 16, 32, 64, 128, 192, 256];
    let now = format!("{} frames", open.table.long);
    let mut to = None;
    let list = egui::ComboBox::from_id_salt(desk.id_of("lengths"))
        .selected_text(egui::RichText::new(&now).size(VALUE))
        .width(78.0)
        .height(420.0)
        .show_ui(ui, |ui| {
            ui.label("Spread what there is over");
            for n in LENGTHS {
                if ui.selectable_label(false, format!("{n}")).clicked() {
                    to = Some((n, true));
                }
            }
            ui.separator();
            ui.menu_button("Cut off after", |ui| {
                for n in LENGTHS.into_iter().filter(|n| *n < open.table.long) {
                    if ui.button(format!("{n}")).clicked() {
                        to = Some((n, false));
                        ui.close();
                    }
                }
            });
            if ui.button("Make every one a frame of its own").clicked() {
                to = Some((0, true));
            }
        });
    super::super::super::retro::named(&list.response, "How many frames", &now);
    if let Some((n, spread)) = to {
        let last = (open.table.long - 1).max(1) as f32;
        if spread && n > 0 {
            let part = open.at as f32 / last;
            state.editor.frame = (part * (n - 1) as f32).round() as usize;
        }
        once(desk, own, open, state, |t| match (n, spread) {
            (0, _) => t.fix(),
            (n, true) => t.spread(n),
            (n, false) => t.cut(n),
        });
    }
}
