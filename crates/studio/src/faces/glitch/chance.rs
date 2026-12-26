//! **What is done to the slices, by lot**: how many of them, and a bar for how
//! often each treatment comes up among those. The number over a bar is what
//! share of all the slices that makes.

use applause_session::effects::glitch::moves::Dest;
use applause_session::effects::glitch::params::param as p;
use applause_session::effects::glitch::treat::Kind;
use egui::{
    pos2, vec2, Align2, CornerRadius, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui,
};

use super::super::controls::{small, wheel, NAME};
use super::super::desk::{Desk, Unit};
use super::super::plot;
use super::leads::{self, Leads};
use super::picture::colour;
use super::Pick;
use crate::clicks::Twice as _;
use crate::{a11y, intent, theme};

/// The line of names under the bars.
const NAMES: f32 = 15.0;
/// How wide the first is, which says how many of the slices are touched.
const FIRST: f32 = 62.0;

/// A bar whose top is wherever the pointer takes it. The value it shows.
fn bar(desk: &mut Desk<'_, '_>, ui: &Ui, rect: Rect, param: u32) -> (Response, f32) {
    let id = desk.id(param);
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let info = desk.info(param);
    let mut shown = desk.value(param);
    a11y::slider(&resp, &info.name, shown.into());
    if resp.twice() {
        desk.reset(ui, param);
        return (resp, info.default);
    }
    let from = rect.shrink2(vec2(0.0, 2.0));
    if let Some(at) = resp.interact_pointer_pos().filter(|_| resp.dragged()) {
        shown = ((from.max.y - at.y) / from.height()).clamp(0.0, 1.0);
        // The ends, and nothing at all, are easy to come to.
        if shown < 0.03 {
            shown = 0.0;
        }
        desk.drag(ui, &resp, id, &[(param, shown)]);
    }
    if resp.drag_stopped() {
        intent::end_drag(ui, id);
    }
    if resp.hovered() {
        let (notches, fine) = wheel(ui);
        if notches != 0.0 {
            let step = if fine { 0.01 } else { 0.05 };
            shown = (shown + notches * step).clamp(0.0, 1.0);
            desk.nudge(ui, id, &[(param, shown)]);
        }
    }
    desk.menu(&resp, param, Unit::Percent);
    (resp, shown)
}

pub fn show(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, picked: &mut Pick, leads: &Leads) {
    let first = Rect::from_min_size(rect.min, vec2(FIRST, rect.height()));
    let density = how_many(desk, ui, first, leads);
    let mut rest = rect;
    rest.min.x += FIRST + 8.0;
    ui.painter()
        .rect_filled(rest, CornerRadius::same(4), super::super::well());

    let kinds = &Kind::ALL[1..];
    let weights: Vec<f32> = kinds.iter().map(|k| desk.value(p::weight(*k))).collect();
    let sum: f32 = weights.iter().sum();
    let wide = rest.width() / kinds.len() as f32;
    for (k, kind) in kinds.iter().enumerate() {
        let column = Rect::from_min_size(
            pos2(rest.min.x + k as f32 * wide, rest.min.y),
            vec2(wide, rest.height()),
        );
        let share = density * weights[k] / sum.max(1e-6);
        weight(desk, ui, column, *kind, share, picked);
    }
    plot::rim(ui.painter(), rest);
}

fn weight(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    column: Rect,
    kind: Kind,
    share: f32,
    picked: &mut Pick,
) {
    let split = column.max.y - NAMES;
    let up = Rect::from_min_max(column.min, pos2(column.max.x, split));
    let (resp, v) = bar(desk, ui, up, p::weight(kind));
    let on = *picked == Pick::Kind(kind);
    let name = Rect::from_min_max(pos2(column.min.x, split), column.max);
    let press = ui.interact(name, desk.id_of(("kind", kind as u8)), Sense::click());
    a11y::toggle(&press, format!("{} controls", kind.name()), on);
    if press.clicked() || resp.drag_started() || resp.clicked() {
        *picked = Pick::Kind(kind);
    }

    let (tint, q) = (colour(kind), ui.painter());
    let lit = resp.hovered() || resp.dragged() || press.hovered();
    if on || lit {
        let faint = if on { 0.16 } else { 0.08 };
        q.rect_filled(
            column.shrink2(vec2(1.0, 0.0)),
            3.0,
            tint.gamma_multiply(faint),
        );
    }
    let inner = up.shrink2(vec2(6.0, 2.0));
    let top = inner.max.y - inner.height() * v;
    let slot = Rect::from_min_max(pos2(inner.min.x, inner.min.y), inner.max);
    q.rect_filled(slot, 2.0, theme::grid().gamma_multiply(0.35));
    if v > 0.0 {
        let full = Rect::from_min_max(pos2(inner.min.x, top), inner.max);
        q.rect_filled(
            full,
            2.0,
            tint.gamma_multiply(if lit { 0.75 } else { 0.55 }),
        );
        let edge = Rect::from_min_size(full.min, vec2(full.width(), 2.0));
        q.rect_filled(edge, 0.0, tint);
        let text = format!("{:.0} %", share * 100.0);
        // Over the bar while there is room there, and in it when there is not.
        let (at, align) = match top - inner.min.y > 13.0 {
            true => (pos2(inner.center().x, top - 1.0), Align2::CENTER_BOTTOM),
            false => (pos2(inner.center().x, top + 3.0), Align2::CENTER_TOP),
        };
        small(q, at, align, &text, theme::text());
    }
    let ink = match (on || lit, v > 0.0) {
        (true, _) => theme::text(),
        (false, true) => theme::text().gamma_multiply(0.85),
        _ => theme::text_dim(),
    };
    let font = FontId::proportional(NAME);
    let middle = Align2::CENTER_CENTER;
    q.text(name.center(), middle, kind.short(), font, ink);
    resp.on_hover_text(kind.name());
    press.on_hover_text(format!("{}: click for its controls", kind.name()));
}

/// How many of the slices anything is done to. As it is with what moves it left
/// out.
fn how_many(desk: &mut Desk<'_, '_>, ui: &Ui, rect: Rect, leads: &Leads) -> f32 {
    let q = ui.painter();
    q.rect_filled(rect, CornerRadius::same(4), super::super::well());
    let up = Rect::from_min_max(rect.min, rect.max - vec2(0.0, NAMES));
    let (resp, v) = bar(desk, ui, up, p::DENSITY);
    let (accent, lit) = (desk.accent, resp.hovered() || resp.dragged());
    let inner = up.shrink2(vec2(8.0, 2.0));
    q.rect_filled(inner, 2.0, theme::grid().gamma_multiply(0.35));
    let y = |v: f32| inner.max.y - inner.height() * v.clamp(0.0, 1.0);
    let full = Rect::from_min_max(pos2(inner.min.x, y(v)), inner.max);
    q.rect_filled(
        full,
        2.0,
        accent.gamma_multiply(if lit { 0.75 } else { 0.55 }),
    );
    let info = desk.info(p::DENSITY);
    for (k, l) in leads.on(Dest::Density).enumerate() {
        let x = inner.max.x + 3.0 - 2.5 * k as f32;
        let near = if l.from.both_ways() { v - l.by } else { v };
        let ends = [near, leads::travel(info, v, Dest::Density, l.by)].map(y);
        let line = Stroke::new(1.8, leads::colour(l.from));
        q.vline(x, ends[1].min(ends[0])..=ends[0].max(ends[1]), line);
    }
    let text = format!("{:.0} %", v * 100.0);
    let font = FontId::proportional(12.0);
    q.text(
        inner.center(),
        Align2::CENTER_CENTER,
        text,
        font,
        theme::text(),
    );
    let under = pos2(rect.center().x, rect.max.y - NAMES * 0.5);
    small(
        q,
        under,
        Align2::CENTER_CENTER,
        "how many",
        theme::text_dim(),
    );
    q.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, theme::grid_bar()),
        StrokeKind::Inside,
    );
    leads::catch(desk, ui, &resp, None, Dest::Density, leads);
    resp.on_hover_text("How many of the slices anything is done to");
    v
}
