//! **The matrix, as a table.** A column for each operator that pushes, a row for
//! each that is pushed, and under them a row for how much of each is heard. Drag
//! a cell up or down; double-click it for nothing. The squares from corner to
//! corner are where an operator meets itself: its feedback. An operator that is
//! off is on as soon as a cell in its column is turned.
//!
//! A cell fills from the bottom for as much as it is above nothing, and from the
//! top, in another colour, for as much as it is under. It glows with what is
//! really going through it, which is that times how loud the operator over it is
//! now.
//!
//! All eighty-odd of them are two shapes, whatever is in them.

use applause_session::fm::params::{cell, index, knob, op, OPS};
use applause_session::fm::{dest, told};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, FontId, Mesh, Pos2, Rect, Sense, Shape};
use egui::{Stroke, StrokeKind, Ui};

use super::super::controls::small;
use super::super::desk::{Desk, Unit};
use super::super::wires::{self, Wires};
use super::{sign, State};
use crate::clicks::Twice as _;
use crate::{a11y, intent, theme};

/// Room for the numbers beside and over it.
const LEFT: f32 = 36.0;
const OVER: f32 = 16.0;

/// Where everything in it is.
#[derive(Clone, Copy)]
struct Places {
    rect: Rect,
    each: egui::Vec2,
}

impl Places {
    fn new(rect: Rect) -> Self {
        let wide = (rect.width() - LEFT) / OPS as f32;
        let high = (rect.height() - OVER - 4.0) / (OPS + 1) as f32;
        Self {
            rect,
            each: vec2(wide, high).max(vec2(1.0, 1.0)),
        }
    }

    /// The row under the eight is a little apart from them.
    fn cell(&self, to: usize, from: usize) -> Rect {
        let apart = if to == OPS { 4.0 } else { 0.0 };
        let at = vec2(
            LEFT + from as f32 * self.each.x,
            OVER + to as f32 * self.each.y + apart,
        );
        Rect::from_min_size(self.rect.min + at, self.each).shrink(1.0)
    }

    fn over(&self, from: usize) -> Rect {
        let cell = self.cell(0, from);
        Rect::from_min_max(
            pos2(cell.min.x, self.rect.min.y),
            pos2(cell.max.x, cell.min.y),
        )
    }

    fn beside(&self, to: usize) -> Rect {
        let cell = self.cell(to, 0);
        Rect::from_min_max(
            pos2(self.rect.min.x, cell.min.y),
            pos2(cell.min.x - 2.0, cell.max.y),
        )
    }
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    now: Option<&[f32]>,
    state: &mut State,
    wires: &Wires<'_>,
) {
    let places = Places::new(rect);
    let mut fills = Mesh::default();
    let mut words: Vec<(Pos2, String, Color32)> = Vec::new();
    let mut under: Option<(usize, usize)> = None;
    let mut dropped = None;
    let on: [bool; OPS] = std::array::from_fn(|n| desk.is_on(op(n, knob::ON)));
    let loud = |n: usize| now.filter(|_| on[n]).map_or(0.0, |r| r[told::LEVEL + n]);

    for to in 0..=OPS {
        // What is heard of an operator has a knob beside its wave as well.
        desk.twice = to == OPS;
        for from in 0..OPS {
            let rect = places.cell(to, from);
            let param = match to < OPS {
                true => cell(to, from),
                false => op(from, knob::OUTPUT),
            };
            let resp = ui.interact(rect, desk.id(param), Sense::click_and_drag());
            let before = desk.out.len();
            let info = desk.info(param);
            let value = desk.value(param);
            let named = match to < OPS {
                true => info.name.clone(),
                false => format!("Operator {} heard", from + 1),
            };
            a11y::slider(&resp, named, value.into());
            let shown = match resp.twice() {
                true => {
                    // Nothing, whatever it begins with.
                    desk.set(&[(param, 0.0)]);
                    intent::end_drag(ui, desk.id(param));
                    0.0
                }
                false => desk.turn(ui, &resp, param, value),
            };
            if shown != 0.0 && !on[from] {
                desk.along(before, &[(op(from, knob::ON), 1.0)]);
            }
            desk.menu(&resp, param, Unit::Percent);
            if resp.hovered() || resp.dragged() {
                under = Some((to, from));
            }
            if resp.clicked() {
                state.op = if to < OPS { to } else { from };
            }

            let picked = state.op == from || state.op == to;
            fills.add_colored_rect(rect, ground(to == from, picked));
            let tint = match to < OPS {
                true => sign(desk, shown),
                false => theme::text_dim().gamma_multiply(0.6),
            };
            if shown != 0.0 {
                let high = (rect.height() - 2.0) * shown.abs().min(1.0);
                let well = rect.shrink(1.0);
                let y = match shown < 0.0 {
                    true => well.min.y..=well.min.y + high,
                    false => well.max.y - high..=well.max.y,
                };
                let glow = 0.3 + 0.5 * loud(from).sqrt().min(1.0);
                let bar = Rect::from_x_y_ranges(well.x_range(), y);
                fills.add_colored_rect(bar, tint.gamma_multiply(glow));
                let text = format!("{:.0}", shown * 100.0);
                words.push((rect.center(), text, theme::text()));
            } else if to == from {
                words.push((
                    rect.center(),
                    "fb".into(),
                    theme::text_dim().gamma_multiply(0.5),
                ));
            }
            let moved = match to < OPS {
                true => dest::CELLS + 8 * to + from,
                false => dest::op(dest::OUTPUT, from),
            };
            for (k, wire) in wires.on(moved).enumerate() {
                let at = pos2(rect.max.x - 4.0 - 5.0 * k as f32, rect.max.y - 4.0);
                let r = if wires.lit(wire) { 3.0 } else { 2.0 };
                let dot = Rect::from_center_size(at, vec2(2.0 * r, 2.0 * r));
                fills.add_colored_rect(dot, wires::colour(wire.from));
            }
            if desk.automated(param) {
                let at = Rect::from_min_size(rect.min + vec2(2.0, 2.0), vec2(3.0, 3.0));
                fills.add_colored_rect(at, theme::lane_curve());
            }
            // A chip is caught once everything is drawn, or its ring is under it.
            if resp.contains_pointer() {
                dropped = Some((resp.clone(), moved));
            }
            resp.on_hover_cursor(CursorIcon::ResizeVertical);
        }
    }
    desk.twice = false;

    let p = ui.painter();
    p.add(Shape::mesh(fills));
    if let Some((to, from)) = under {
        let line = Stroke::new(1.0, theme::text_dim());
        p.rect_stroke(places.cell(to, from), 2.0, line, StrokeKind::Outside);
    }
    let font = FontId::proportional(10.0);
    for (at, text, ink) in words {
        p.text(at, Align2::CENTER_CENTER, text, font.clone(), ink);
    }
    if let Some((resp, moved)) = dropped {
        wires.catch(desk, ui, &resp, None, moved);
    }
    numbers(desk, ui, &places, state, under);
    if let Some((to, from)) = under {
        say(desk, ui, &places, to, from);
    }
}

/// What a cell is drawn on: another shade where an operator meets itself, and
/// lighter in the column and the row of the one that is picked.
fn ground(itself: bool, picked: bool) -> Color32 {
    let base = theme::slot();
    let base = match itself {
        true => base.lerp_to_gamma(theme::text_dim(), 0.16),
        false => base,
    };
    match picked {
        true => base.lerp_to_gamma(theme::text(), 0.06),
        false => base,
    }
}

/// The numbers over and beside it, which pick an operator.
fn numbers(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    places: &Places,
    state: &mut State,
    under: Option<(usize, usize)>,
) {
    let lit = |ui: &Ui, rect: Rect, text: &str, on: bool, hot: bool| {
        let ink = match (on, hot) {
            (true, _) => desk.accent,
            (_, true) => theme::text(),
            _ => theme::text_dim(),
        };
        small(
            ui.painter(),
            rect.center(),
            Align2::CENTER_CENTER,
            text,
            ink,
        );
    };
    for n in 0..OPS {
        for (over, rect) in [(true, places.over(n)), (false, places.beside(n))] {
            let id = desk.id_of(("matrix number", over, n));
            let resp = ui.interact(rect, id, Sense::click());
            let which = if over { "from" } else { "on to" };
            a11y::button(&resp, format!("Operator {}, {which}", n + 1));
            if resp.clicked() {
                state.op = n;
            }
            let hot = resp.hovered()
                || under.is_some_and(|(to, from)| if over { from == n } else { to == n });
            let text = match over {
                true => format!("{}", n + 1),
                false => format!("on {}", n + 1),
            };
            lit(ui, rect, &text, state.op == n, hot);
        }
    }
    let hot = under.is_some_and(|(to, _)| to == OPS);
    lit(ui, places.beside(OPS), "heard", false, hot);
}

/// What the cell under the pointer is and does, beside the title.
fn say(desk: &Desk<'_, '_>, ui: &Ui, places: &Places, to: usize, from: usize) {
    let text = match to < OPS {
        true => {
            let amount = desk.value(cell(to, from));
            let radians = std::f32::consts::TAU * index(amount);
            let who = match to == from {
                true => format!("{} on itself", from + 1),
                false => format!("{} on {}", from + 1, to + 1),
            };
            format!(
                "{who}: {:+.0} %, index {:.2}",
                amount * 100.0,
                radians.abs()
            )
        }
        false => {
            let heard = desk.value(op(from, knob::OUTPUT));
            format!("{} heard: {:.0} %", from + 1, heard * 100.0)
        }
    };
    let at = pos2(
        places.rect.min.x + 38.0,
        places.rect.min.y - super::TITLE * 0.5,
    );
    small(
        ui.painter(),
        at,
        Align2::LEFT_CENTER,
        &text,
        theme::text_dim(),
    );
}
