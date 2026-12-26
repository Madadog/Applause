//! **The pattern, drawn by hand**: a treatment for every step, picked out of
//! the row over them, as high as there is much of it. The strip under the steps
//! ties one to the one before, so that they are one slice. And the lane, a line
//! of levels for moving other things.

use applause_model::document::Command;
use applause_model::plugin::{Patch, PluginCommand};
use applause_session::effects::glitch::params::param as p;
use applause_session::effects::glitch::pattern::Pattern;
use applause_session::effects::glitch::told;
use applause_session::effects::glitch::treat::Kind;
use egui::{
    pos2, vec2, Align2, CornerRadius, CursorIcon, FontId, Painter, Pos2, Rect, Response, Sense,
    Stroke, Ui,
};

use super::super::controls::KNOB;
use super::super::desk::{Desk, Unit};
use super::super::grid::Grid;
use super::super::plot;
use super::picture::colour;
use super::Pick;
use crate::{a11y, intent, theme};

const PALETTE: f32 = 16.0;
const TIES: f32 = 9.0;
/// Levels of the lane, either way from the middle.
const LEVELS: i32 = 16;

pub fn read(desk: &Desk<'_, '_>) -> Pattern {
    let kept = desk.instance.state.as_deref().and_then(Pattern::from_bytes);
    kept.unwrap_or_default()
}

/// Everything as it is but for what is drawn.
fn patch(desk: &Desk<'_, '_>, pattern: &Pattern) -> Command {
    PluginCommand::SetPatch {
        track: desk.track,
        slot: desk.slot,
        patch: Patch {
            params: desk.instance.params.clone(),
            state: Some(pattern.to_bytes().into()),
            ..Patch::default()
        },
    }
    .into()
}

/// How many steps and how long, beside what is drawn.
pub fn lengths(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect) {
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        let (at, _) = ui.allocate_exact_size(vec2(rect.width(), KNOB.y), Sense::hover());
        let at = Rect::from_center_size(at.center(), KNOB);
        desk.knob_at(ui, at, p::STEPS, "steps", Unit::Plain);
        desk.choice(ui, p::STEP, "each", rect.width());
    });
}

/// The steps, and the row of what to draw them with.
pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    now: Option<&[f32]>,
    picked: &mut Pick,
    brush: &mut Kind,
) {
    let row = Rect::from_min_size(rect.min, vec2(rect.width(), PALETTE));
    palette(desk, ui, row, picked, brush);
    let mut rest = rect;
    rest.min.y += PALETTE + 3.0;
    let mut pattern = read(desk);
    let count = desk.value(p::STEPS).round().clamp(1.0, 32.0) as usize;
    let playing = now
        .filter(|r| r[told::FLAGS] as u32 & 4 != 0)
        .map(|r| r[told::STEP] as usize);

    let cells = Rect::from_min_max(rest.min, rest.max - vec2(0.0, TIES));
    let ties = Rect::from_min_max(pos2(rest.min.x, cells.max.y), rest.max);
    let id = desk.id_of("steps");
    // One thing to take hold of, and where it was pressed says which half was
    // meant: the pointer is never far from the other.
    let resp = ui.interact(rest, id, Sense::drag());
    a11y::button(&resp, "The steps");
    let under = ui.interact(ties, desk.id_of("ties"), Sense::hover());
    a11y::button(&under, "The ties");
    let pressed = ui.input(|i| i.pointer.press_origin());
    let new = match pressed.is_some_and(|at| at.y >= ties.min.y) {
        true => tie(&resp, ties, count, &mut pattern),
        false => stroke(ui, &resp, cells, count, *brush, &mut pattern),
    };
    paint(&ui.painter_at(rest), cells, ties, &pattern, count, playing);
    plot::rim(ui.painter(), rest);
    if new || resp.drag_stopped() {
        let command = patch(desk, &pattern);
        desk.out.extend(intent::drag(ui, &resp, id, |_| command));
    }
    let resp = resp.on_hover_cursor(CursorIcon::Crosshair);
    if let (Some(at), false) = (resp.hover_pos(), resp.dragged()) {
        resp.on_hover_text_at_pointer(says(&pattern, step_at(cells, count, at.x), at, ties, count));
    }
}

fn step_at(rect: Rect, count: usize, x: f32) -> usize {
    let wide = rect.width() / count as f32;
    (((x - rect.min.x) / wide).max(0.0) as usize).min(count - 1)
}

/// What is under the pointer, in words.
fn says(pattern: &Pattern, n: usize, at: Pos2, ties: Rect, count: usize) -> String {
    if at.y >= ties.min.y {
        return "Click under a step to make it part of the one before".into();
    }
    let n = pattern.head(n, count);
    match pattern.steps[n].kind {
        Kind::Nothing => format!("Step {}: nothing", n + 1),
        kind => {
            let much = pattern.steps[n].amount * 100.0;
            let (name, how) = (kind.name(), kind.amount());
            format!("Step {}: {name}, {much:.0} %\nHow high is {how}", n + 1)
        }
    }
}

fn palette(desk: &Desk<'_, '_>, ui: &Ui, rect: Rect, picked: &mut Pick, brush: &mut Kind) {
    let wide = rect.width() / Kind::ALL.len() as f32;
    let q = ui.painter();
    for (k, kind) in Kind::ALL.into_iter().enumerate() {
        let at = pos2(rect.min.x + k as f32 * wide, rect.min.y);
        let chip = Rect::from_min_size(at, vec2(wide - 3.0, rect.height()));
        let resp = ui.interact(chip, desk.id_of(("brush", k)), Sense::click());
        let on = *brush == kind;
        a11y::toggle(&resp, format!("Draw {}", kind.name().to_lowercase()), on);
        if resp.clicked() {
            (*brush, *picked) = (kind, Pick::Kind(kind));
        }
        let tint = colour(kind);
        let (fill, ink) = match on {
            true => (tint, super::super::ink(tint)),
            false => (
                tint.gamma_multiply(if resp.hovered() { 0.45 } else { 0.22 }),
                theme::text(),
            ),
        };
        q.rect_filled(chip, CornerRadius::same(3), fill);
        let name = if kind == Kind::Nothing {
            "None"
        } else {
            kind.short()
        };
        let font = FontId::proportional(9.5);
        q.text(chip.center(), Align2::CENTER_CENTER, name, font, ink);
        resp.on_hover_text(format!("Draw with {}", kind.name().to_lowercase()));
    }
}

/// What the pointer does to the steps. Whether it changed anything.
fn stroke(
    ui: &Ui,
    resp: &Response,
    rect: Rect,
    count: usize,
    brush: Kind,
    pattern: &mut Pattern,
) -> bool {
    let Some(at) = resp.interact_pointer_pos().filter(|_| resp.dragged()) else {
        return false;
    };
    let was: Pos2 = match resp.drag_started() {
        true => at,
        false => ui.data(|d| d.get_temp(resp.id)).unwrap_or(at),
    };
    ui.data_mut(|d| d.insert_temp(resp.id, at));
    let up = ((rect.max.y - 3.0 - at.y) / (rect.height() - 6.0)).clamp(0.0, 1.0);
    let amount = (up * 20.0).round() / 20.0;
    let only_how_much = ui.input(|i| i.modifiers.shift);
    let (a, b) = (step_at(rect, count, was.x), step_at(rect, count, at.x));
    let before = pattern.clone();
    for n in a.min(b)..=a.max(b) {
        let n = pattern.head(n, count);
        let s = &mut pattern.steps[n];
        if !only_how_much {
            s.kind = brush;
        }
        s.amount = amount;
    }
    *pattern != before
}

/// A press under a step ties it to the one before, or lets it go.
fn tie(resp: &Response, rect: Rect, count: usize, pattern: &mut Pattern) -> bool {
    let at = resp.interact_pointer_pos().filter(|_| resp.drag_started());
    let n = at.map_or(0, |at| step_at(rect, count, at.x));
    if n > 0 {
        pattern.steps[n].tied ^= true;
    }
    n > 0
}

fn paint(
    q: &Painter,
    cells: Rect,
    ties: Rect,
    pattern: &Pattern,
    count: usize,
    playing: Option<usize>,
) {
    q.rect_filled(
        cells.union(ties),
        CornerRadius::same(4),
        super::super::well(),
    );
    let wide = cells.width() / count as f32;
    let x = |n: usize| cells.min.x + n as f32 * wide;
    for n in (0..count).step_by(8) {
        let four = Rect::from_x_y_ranges(x(n)..=x((n + 4).min(count)), cells.y_range());
        q.rect_filled(four, 0.0, theme::grid().gamma_multiply(0.3));
    }
    let mut n = 0;
    while n < count {
        let end = (n + 1..count).find(|k| pattern.begins(*k)).unwrap_or(count);
        let whole = Rect::from_x_y_ranges(x(n) + 1.0..=x(end) - 1.0, cells.y_range());
        step(q, whole, pattern.steps[n].kind, pattern.steps[n].amount);
        let y = ties.center().y;
        let line = Stroke::new(2.0, theme::text_dim());
        if end > n + 1 {
            let from = pos2(x(n) + 0.5 * wide, y);
            q.line_segment([from, pos2(x(end) - 0.5 * wide, y)], line);
        }
        for k in n..end {
            let size = if k == n { 2.2 } else { 1.6 };
            let faint = if end > n + 1 { 1.0 } else { 0.35 };
            let ink = theme::text_dim().gamma_multiply(faint);
            q.circle_filled(pos2(x(k) + 0.5 * wide, y), size, ink);
        }
        n = end;
    }
    if let Some(n) = playing.filter(|n| *n < count) {
        let at = Rect::from_x_y_ranges(x(n)..=x(n + 1), cells.y_range());
        q.rect_filled(at, 0.0, theme::playhead().gamma_multiply(0.2));
        let top = Rect::from_min_size(at.min, vec2(wide, 2.0));
        q.rect_filled(top, 0.0, theme::playhead());
    }
}

/// One of them: as high as there is much of it, or up and down from the middle
/// for what goes two ways.
fn step(q: &Painter, rect: Rect, kind: Kind, amount: f32) {
    if kind == Kind::Nothing {
        return;
    }
    let tint = colour(kind);
    q.rect_filled(rect, 2.0, tint.gamma_multiply(0.18));
    let inner = rect.shrink2(vec2(0.0, 3.0));
    let y = |v: f32| inner.max.y - inner.height() * v;
    let zero = if kind.both_ways() { 0.5 } else { 0.0 };
    let (a, b) = (y(amount.max(zero)), y(amount.min(zero)));
    let bar = Rect::from_x_y_ranges(rect.x_range(), a..=b.max(a + 1.0));
    q.rect_filled(bar, 2.0, tint.gamma_multiply(0.6));
    let edge = Rect::from_x_y_ranges(rect.x_range(), y(amount) - 1.0..=y(amount) + 1.0);
    q.rect_filled(edge, 0.0, tint);
    let name = match rect.width() {
        w if w > 66.0 => kind.name(),
        w if w > 28.0 => kind.short(),
        _ => return,
    };
    // Over the line that says how much, or under it when there is no room.
    let line = y(amount);
    let (at, align) = match line - rect.min.y > 14.0 {
        true => (line - 2.0, Align2::CENTER_BOTTOM),
        false => (line + 2.0, Align2::CENTER_TOP),
    };
    let font = FontId::proportional(9.5);
    q.text(pos2(rect.center().x, at), align, name, font, theme::text());
}

/// The line of levels that moves whatever it is led to.
pub fn lane(desk: &mut Desk<'_, '_>, ui: &Ui, rect: Rect, now: Option<&[f32]>) {
    let mut pattern = read(desk);
    let count = desk.value(p::LANE_STEPS).round().clamp(1.0, 32.0) as usize;
    let level = |v: f32| (v * LEVELS as f32).round() as i32;
    let steps: Vec<i32> = pattern.lane[..count].iter().map(|v| level(*v)).collect();
    let grid = Grid {
        name: "The lane",
        steps: &steps,
        low: -LEVELS,
        high: LEVELS,
        zero: 0,
        lines: 0,
        accent: super::leads::colour(applause_session::effects::glitch::moves::Source::Lane),
        playing: now
            .filter(|r| r[told::FLAGS] as u32 & 4 != 0)
            .map(|r| r[told::LANE_STEP] as usize),
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(4), super::super::well());
    let id = desk.id_of("lane");
    let (resp, new) = grid.show(ui, rect, id);
    plot::rim(ui.painter(), rect);
    if let Some(new) = &new {
        for (v, n) in pattern.lane.iter_mut().zip(new) {
            *v = *n as f32 / LEVELS as f32;
        }
    }
    if new.is_some() || resp.drag_stopped() {
        let command = patch(desk, &pattern);
        desk.out.extend(intent::drag(ui, &resp, id, |_| command));
    }
}
