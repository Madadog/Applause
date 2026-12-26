//! **The matrix, as eight dots and the arrows between them.** Pull an arrow out
//! of one operator and let go of it over another, and the one pushes the other;
//! over itself, and it is fed back. The number on an arrow is how far: drag it up
//! or down, double-click it and the arrow is gone.
//!
//! The eight stand in a ring, where a straight line between any two of them
//! passes over no other. Each arrow bows a little to one side, so that two that
//! go there and back are two.

use applause_session::fm::algorithms::{Algorithm, ALGORITHMS};
use applause_session::fm::params::{cell, knob, op, OPS};
use applause_session::fm::{dest, told};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, FontId, Painter, Pos2, Rect, Sense};
use egui::{Shape, Stroke, Ui, Vec2};

use super::super::controls::{small, NAME};
use super::super::desk::{Desk, Unit};
use super::super::ink;
use super::super::wires::{self, Wires};
use super::{sign, State};
use crate::clicks::Twice as _;
use crate::{a11y, intent, theme};

const DOT: f32 = 18.0;
/// How far an operator pushes another to begin with, and itself.
const FIRST: f32 = 0.35;
const FEEDBACK: f32 = 0.2;

/// Where operator `n` is, in a ring that fills `rect`: the first at the bottom
/// on the left, since that is the one that is heard from the start.
fn place(rect: Rect, n: usize) -> Pos2 {
    let part = (n as f32 + 0.5) / OPS as f32 + 0.5;
    let (sin, cos) = (std::f32::consts::TAU * part).sin_cos();
    let room = (rect.size() * 0.5 - vec2(DOT + 16.0, DOT + 13.0)).max(Vec2::ZERO);
    rect.center() + vec2(sin * room.x, -cos * room.y)
}

/// An arrow's line, bowed to its right.
struct Bow {
    from: Pos2,
    by: Pos2,
    to: Pos2,
}

impl Bow {
    fn new(from: Pos2, to: Pos2) -> Self {
        let way = (to - from).normalized();
        let aside = way.rot90();
        let long = from.distance(to);
        let by = from + (to - from) * 0.5 + aside * (6.0 + 0.09 * long);
        // It begins and ends at the edges of the dots.
        let out = (by - from).normalized();
        let into = (to - by).normalized();
        Self {
            from: from + out * (DOT + 1.0),
            by,
            to: to - into * (DOT + 3.0),
        }
    }

    /// An operator's arrow to itself, on the outside of the ring.
    fn round(at: Pos2, middle: Pos2) -> [Pos2; 4] {
        let out = (at - middle).normalized();
        let side = out.rot90();
        let edge = |s: f32| at + (out + side * s).normalized() * (DOT + 1.5);
        let far = |s: f32| at + out * (DOT + 22.0) + side * s * 16.0;
        [edge(-0.6), far(-1.0), far(1.0), edge(0.6)]
    }

    fn at(&self, t: f32) -> Pos2 {
        let a = self.from.lerp(self.by, t);
        a.lerp(self.by.lerp(self.to, t), t)
    }
}

fn head(p: &Painter, at: Pos2, way: Vec2, colour: Color32, size: f32) {
    let (way, side) = (
        way.normalized() * size,
        way.normalized().rot90() * size * 0.6,
    );
    let points = vec![at + way * 0.6, at - way * 0.6 + side, at - way * 0.6 - side];
    p.add(Shape::convex_polygon(points, colour, Stroke::NONE));
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    now: Option<&[f32]>,
    state: &mut State,
    wires: &Wires<'_>,
) {
    let whole = ui.painter_at(rect);
    super::super::plot::sink(&whole, rect);
    let ring = rect.shrink(4.0);
    let at: [Pos2; OPS] = std::array::from_fn(|n| place(ring, n));
    let loud = |n: usize| now.map_or(0.0, |r| r[told::LEVEL + n].clamp(0.0, 1.0));

    // Under the dots the arrows, and over both what is taken hold of.
    let mut badges = Vec::new();
    for to in 0..OPS {
        for from in 0..OPS {
            let amount = desk.value(cell(to, from));
            let moved = dest::CELLS + 8 * to + from;
            if amount == 0.0 && wires.on(moved).next().is_none() {
                continue;
            }
            let glow = 0.4 + 0.6 * loud(from).sqrt();
            let tint = match amount {
                0.0 => theme::text_dim(),
                _ => sign(desk, amount),
            };
            let tint = tint.gamma_multiply(glow);
            let stroke = Stroke::new(1.0 + 3.0 * amount.abs(), tint);
            let size = 5.0 + 3.0 * amount.abs();
            let badge = match to == from {
                true => {
                    let points = Bow::round(at[to], ring.center());
                    let [_, a, b, end] = points;
                    let line = egui::epaint::CubicBezierShape::from_points_stroke(
                        points,
                        false,
                        Color32::TRANSPARENT,
                        stroke,
                    );
                    whole.add(line);
                    head(&whole, end, end - b, tint, size);
                    a.lerp(b, 0.5) - (a.lerp(b, 0.5) - at[to]).normalized() * 6.0
                }
                false => {
                    let bow = Bow::new(at[from], at[to]);
                    let line = egui::epaint::QuadraticBezierShape::from_points_stroke(
                        [bow.from, bow.by, bow.to],
                        false,
                        Color32::TRANSPARENT,
                        stroke,
                    );
                    whole.add(line);
                    head(&whole, bow.to, bow.to - bow.by, tint, size);
                    bow.at(0.36)
                }
            };
            badges.push((to, from, badge));
        }
    }
    pulling(ui, &whole, &at, state, desk.accent);
    for (n, at) in at.into_iter().enumerate() {
        dot(desk, ui, &whole, n, at, loud(n), state, wires);
    }
    for (to, from, at) in badges {
        badge(desk, ui, &whole, to, from, at, wires);
    }
    let any = (0..OPS * OPS).any(|k| desk.value(cell(k / OPS, k % OPS)) != 0.0);
    if !any {
        let text = "Pull an arrow from one to another";
        let ink = theme::text_dim();
        small(&whole, rect.center(), Align2::CENTER_CENTER, text, ink);
    }
    super::super::plot::rim(&whole, rect);
}

/// The arrow that is being pulled, up to the pointer.
fn pulling(ui: &Ui, p: &Painter, at: &[Pos2; OPS], state: &State, colour: Color32) {
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let (Some((from, _)), Some(to)) = (state.pulled, pointer) else {
        return;
    };
    let from = at[from];
    if from.distance(to) > DOT {
        p.line_segment([from, to], Stroke::new(2.0, colour));
        head(p, to, to - from, colour, 7.0);
    }
}

/// An operator: its number, how loud it is, what it is tuned to and whether it
/// is heard.
#[allow(clippy::too_many_arguments)]
fn dot(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    p: &Painter,
    n: usize,
    at: Pos2,
    loud: f32,
    state: &mut State,
    wires: &Wires<'_>,
) {
    let reach = Rect::from_center_size(at, Vec2::splat(2.0 * DOT));
    let resp = ui.interact(reach, desk.id_of(("dot", n)), Sense::click_and_drag());
    a11y::button(&resp, format!("Operator {}: pull an arrow", n + 1));
    let picked = state.op == n;
    let heard = desk.value(op(n, knob::OUTPUT));

    // An operator the pointer is over as an arrow is let go of is where it goes.
    let over = ui
        .input(|i| i.pointer.hover_pos())
        .is_some_and(|x| x.distance(at) < DOT + 5.0);
    if resp.clicked() || resp.drag_started() {
        state.op = n;
    }
    if resp.drag_started() {
        state.pulled = Some((n, false));
    }
    if let Some((from, left)) = &mut state.pulled {
        if *from == n && !over {
            *left = true;
        }
        let far = *left || *from != n;
        let let_go = ui.input(|i| i.pointer.any_released());
        if let_go && over && far {
            let param = cell(n, *from);
            if desk.value(param) == 0.0 {
                let first = if *from == n { FEEDBACK } else { FIRST };
                desk.set(&[(param, first)]);
            }
        }
    }
    if resp.drag_stopped() {
        state.pulled = None;
    }

    let aimed = state
        .pulled
        .is_some_and(|(from, left)| over && (from != n || left));
    let base = theme::row_alt();
    let fill = match heard > 0.0 {
        true => base.lerp_to_gamma(desk.accent, 0.25 + 0.75 * loud.sqrt() * heard),
        false => base.lerp_to_gamma(theme::text_dim(), 0.15 + 0.5 * loud.sqrt()),
    };
    let edge = match () {
        () if picked || aimed => Stroke::new(2.0, desk.accent),
        () if resp.hovered() => Stroke::new(1.5, theme::text()),
        () => Stroke::new(1.0, theme::grid_bar()),
    };
    // One that is not heard and pushes nobody stands back.
    let faint = match super::operator::takes_part(desk, n) {
        true => 1.0,
        false => 0.45,
    };
    p.circle(at, DOT, fill.gamma_multiply(faint), edge);
    let ink = match heard > 0.0 && loud > 0.2 {
        true => ink(fill),
        false => theme::text(),
    };
    let ink = ink.gamma_multiply(faint);
    let write = |down: f32, size: f32, text: &str| {
        let at = at + vec2(0.0, down);
        let font = FontId::proportional(size);
        p.text(at, Align2::CENTER_CENTER, text, font, ink);
    };
    write(-5.0, 13.0, &format!("{}", n + 1));
    let tuned = super::operator::tuned(desk, n);
    write(7.5, 9.0, tuned.trim_start_matches("× "));
    let level = dest::op(dest::LEVEL, n);
    wires.catch(desk, ui, &resp, Some((at, DOT + 3.0)), level);
    resp.on_hover_cursor(CursorIcon::Grab)
        .on_hover_text("Pull an arrow to the one it is to modulate");
}

/// The number on an arrow.
fn badge(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    p: &Painter,
    to: usize,
    from: usize,
    at: Pos2,
    wires: &Wires<'_>,
) {
    let param = cell(to, from);
    let reach = Rect::from_center_size(at, vec2(24.0, 14.0));
    let resp = ui.interact(reach, desk.id(param), Sense::click_and_drag());
    let value = desk.value(param);
    a11y::slider(&resp, &desk.info(param).name, value.into());
    let shown = match resp.twice() {
        true => {
            desk.set(&[(param, 0.0)]);
            intent::end_drag(ui, desk.id(param));
            0.0
        }
        false => desk.turn(ui, &resp, param, value),
    };
    desk.menu(&resp, param, Unit::Percent);
    let lit = resp.hovered() || resp.dragged();
    let fill = if lit {
        theme::row_focus()
    } else {
        theme::slot()
    };
    let line = Stroke::new(
        1.0,
        sign(desk, shown).gamma_multiply(if lit { 1.0 } else { 0.6 }),
    );
    p.rect(reach, 7.0, fill, line, egui::StrokeKind::Inside);
    let text = format!("{:.0}", shown * 100.0);
    let font = FontId::proportional(NAME - 0.5);
    p.text(at, Align2::CENTER_CENTER, text, font, theme::text());
    let moved = dest::CELLS + 8 * to + from;
    for (k, wire) in wires.on(moved).enumerate() {
        let dot = reach.right_top() - vec2(2.0 + 5.0 * k as f32, 0.0);
        p.circle_filled(dot, 2.2, wires::colour(wire.from));
    }
    wires.catch(desk, ui, &resp, None, moved);
    resp.on_hover_cursor(CursorIcon::ResizeVertical)
        .on_hover_text("How far: drag it up or down, double-click for nothing");
}

/// The patterns to begin with, each a picture to click.
pub fn algorithms(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    let id = desk.id_of("algorithms");
    let resp = desk.press(ui, id, "Patterns", "Patterns to begin with", false);
    egui::Popup::menu(&resp).show(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for row in ALGORITHMS.chunks(4) {
            ui.horizontal(|ui| {
                for a in row {
                    let (rect, _) = ui.allocate_exact_size(vec2(112.0, 92.0), Sense::hover());
                    let one = ui.interact(rect, desk.id_of(("pattern", a.name)), Sense::click());
                    a11y::button(&one, format!("Pattern: {}", a.name));
                    pattern(ui.painter(), rect, a, one.hovered(), desk.accent);
                    if one.clicked() {
                        desk.set(&a.sets());
                        ui.close();
                    }
                    one.on_hover_text(a.about);
                }
            });
        }
    });
    resp.on_hover_text("Who modulates whom, as one of the old machines had it");
}

/// Its operators in rows, whoever is heard at the bottom.
fn pattern(p: &Painter, rect: Rect, a: &Algorithm, lit: bool, accent: Color32) {
    let fill = if lit {
        theme::row_focus()
    } else {
        theme::slot()
    };
    p.rect_filled(rect, 4.0, fill);
    let name = pos2(rect.center().x, rect.max.y - 3.0);
    small(p, name, Align2::CENTER_BOTTOM, a.name, theme::text());
    let picture = Rect::from_min_max(rect.min + vec2(8.0, 9.0), rect.max - vec2(8.0, 22.0));
    let rows = rows(a);
    let deepest = rows.iter().copied().max().unwrap_or(0).max(1);
    // One that is heard and pushes another is in a circle, and there are no rows.
    let around = |(from, to): &(u8, u8)| from != to && a.heard.contains(from);
    let around = a.pushes.iter().any(around);
    let there = |n: usize| {
        let n = n as u8 + 1;
        a.heard.contains(&n) || a.pushes.iter().any(|(from, to)| *from == n || *to == n)
    };
    let at: Vec<Pos2> = (0..OPS)
        .map(|n| {
            if around {
                let part = (n as f32 + 0.5) / OPS as f32 + 0.5;
                let way = Vec2::angled(std::f32::consts::TAU * part);
                return picture.center() + way * picture.height() * 0.5;
            }
            let beside: Vec<usize> = (0..OPS)
                .filter(|k| there(*k) && rows[*k] == rows[n])
                .collect();
            let k = beside.iter().position(|k| *k == n).unwrap_or(0) as f32;
            let across = (k + 0.5) / beside.len().max(1) as f32;
            let up = rows[n] as f32 / deepest as f32;
            let y = picture.max.y - up * picture.height();
            pos2(picture.min.x + across * picture.width(), y)
        })
        .collect();
    let line = Stroke::new(1.2, theme::text_dim());
    for (from, to) in a.pushes {
        let (from, to) = (at[*from as usize - 1], at[*to as usize - 1]);
        match from == to {
            true => {
                p.circle_stroke(from + vec2(4.0, -3.0), 4.0, line);
            }
            false => {
                p.line_segment([from, to], line);
            }
        }
    }
    for n in (0..OPS).filter(|n| there(*n)) {
        let heard = a.heard.contains(&(n as u8 + 1));
        let fill = if heard { accent } else { theme::text() };
        p.circle_filled(at[n], 3.2, fill);
    }
}

/// How far over what is heard each operator stands: one more than the lowest it
/// pushes.
fn rows(a: &Algorithm) -> [usize; OPS] {
    let mut rows = [usize::MAX; OPS];
    for n in a.heard {
        rows[*n as usize - 1] = 0;
    }
    for _ in 0..OPS {
        for (from, to) in a.pushes {
            let (from, to) = (*from as usize - 1, *to as usize - 1);
            if from != to && rows[to] != usize::MAX {
                rows[from] = rows[from].min(rows[to] + 1);
            }
        }
    }
    rows.map(|r| if r == usize::MAX { 0 } else { r })
}
