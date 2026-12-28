//! **What moves what, as a list**: every slot there is, two columns of sixteen.
//! In each, what moves, what it moves, how far, what turns that up and down,
//! and how the first is bent.
//!
//! It is the same thirty-two slots the chips fill. What is said here and not
//! there is the last two.

use applause_session::parts::routes::{bend_of, bent};
use applause_session::wavetable::board;
use egui::{pos2, vec2, Align2, CornerRadius, Rect, Sense, Stroke, Ui};

use super::super::controls::{small, VALUE};
use super::super::desk::{Desk, Unit};
use super::super::places::{panel, GAP};
use super::super::plot;
use super::super::wires::{colour, Wires};
use crate::{a11y, theme};

const ROWS: usize = 16;

pub fn show(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, wires: &Wires<'_>) {
    let inner = panel(ui, rect, "");
    let inner = Rect::from_min_max(pos2(inner.min.x, rect.min.y + 6.0), inner.max);
    let wide = (inner.width() - 2.0 * GAP) * 0.5;
    for half in 0..2 {
        let left = inner.min.x + half as f32 * (wide + 2.0 * GAP);
        let column = Rect::from_min_size(pos2(left, inner.min.y), vec2(wide, inner.height()));
        names(ui, column);
        let high = (column.height() - 16.0) / ROWS as f32;
        for k in 0..ROWS {
            let y = column.min.y + 16.0 + k as f32 * high;
            let row = Rect::from_min_size(pos2(left, y), vec2(wide, high - 2.0));
            slot(desk, ui, row, (half * ROWS + k) as u32, wires);
        }
    }
}

/// Where the parts of a row are, from its left.
struct Parts {
    number: Rect,
    from: Rect,
    to: Rect,
    amount: Rect,
    via: Rect,
    curve: Rect,
    out: Rect,
}

fn parts(row: Rect) -> Parts {
    let mut x = row.min.x;
    let mut next = |wide: f32| {
        let one = Rect::from_min_size(pos2(x, row.min.y), vec2(wide, row.height()));
        x += wide + 4.0;
        one
    };
    let left = row.width() - 6.0 * 4.0 - 18.0 - 78.0 - 74.0 - 74.0 - 30.0 - 14.0;
    Parts {
        number: next(18.0),
        from: next(78.0),
        to: next(left),
        amount: next(74.0),
        via: next(74.0),
        curve: next(30.0),
        out: next(14.0),
    }
}

fn names(ui: &Ui, column: Rect) {
    let p = parts(column);
    let all = [
        (p.from, "what"),
        (p.to, "moves"),
        (p.amount, "how far"),
        (p.via, "as much as"),
        (p.curve, "bent"),
    ];
    for (rect, name) in all {
        let at = pos2(rect.min.x + 2.0, rect.min.y + 6.0);
        small(
            ui.painter(),
            at,
            Align2::LEFT_CENTER,
            name,
            theme::text_dim(),
        );
    }
}

fn slot(desk: &mut Desk<'_, '_>, ui: &mut Ui, row: Rect, n: u32, wires: &Wires<'_>) {
    let b = board();
    let at = parts(row);
    let from = b.source_at(desk.value(b.source(n)));
    let to = b.dest_at(desk.value(b.dest(n)));
    let used = from != 0;
    let ink = if used {
        theme::text()
    } else {
        theme::text_dim().gamma_multiply(0.6)
    };
    let number = format!("{}", n + 1);
    if used {
        let dot = pos2(at.number.min.x + 3.0, at.number.center().y);
        ui.painter().circle_filled(dot, 3.0, colour(from));
    }
    small(
        ui.painter(),
        at.number.right_center() - vec2(3.0, 0.0),
        Align2::RIGHT_CENTER,
        &number,
        ink,
    );
    let picked = sources(
        desk,
        ui,
        at.from,
        b.source(n),
        from,
        if used { None } else { Some("–") },
    );
    if let Some(v) = picked {
        desk.set(&[(b.source(n), v as f32)]);
    }
    if !used {
        return;
    }
    dests(desk, ui, at.to, n, to, wires);
    amount(desk, ui, at.amount, n, to);
    if let Some(via) = b.via(n) {
        let now = b.source_at(desk.value(via));
        let picked = sources(desk, ui, at.via, via, now, (now == 0).then_some("always"));
        if let Some(v) = picked {
            desk.set(&[(via, v as f32)]);
        }
    }
    if let Some(curve) = b.curve(n) {
        bends(desk, ui, at.curve, curve);
    }
    let resp = ui.interact(at.out, desk.id_of(("clear", n)), Sense::click());
    a11y::button(&resp, format!("Clear slot {}", n + 1));
    let ink = if resp.hovered() {
        theme::text()
    } else {
        theme::text_dim()
    };
    small(
        ui.painter(),
        at.out.center(),
        Align2::CENTER_CENTER,
        "×",
        ink,
    );
    if resp.clicked() {
        desk.set(&b.nothing(n));
    }
}

/// A button that opens a list, with something written on it.
fn button(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    param: u32,
    text: &str,
    quiet: bool,
) -> egui::Response {
    let resp = ui.interact(rect, desk.id(param), Sense::click());
    super::super::retro::named(&resp, &desk.info(param).name, text);
    let fill = if resp.hovered() {
        theme::row_focus()
    } else {
        theme::slot()
    };
    let line = Stroke::new(1.0, theme::grid());
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(3),
        fill,
        line,
        egui::StrokeKind::Inside,
    );
    let ink = if quiet {
        theme::text_dim()
    } else {
        theme::text()
    };
    let font = egui::FontId::proportional(VALUE - 0.5);
    let galley = p.layout_no_wrap(text.into(), font, ink);
    let y = rect.center().y - 0.5 * galley.size().y;
    ui.painter_at(rect.shrink(1.0))
        .galley(pos2(rect.min.x + 5.0, y), galley, ink);
    resp
}

/// Everything that can move something.
fn sources(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    param: u32,
    now: usize,
    instead: Option<&str>,
) -> Option<usize> {
    let all = &board().sources;
    let text = instead.unwrap_or(&all[now].name);
    let resp = button(desk, ui, rect, param, text, instead.is_some());
    let mut to = None;
    egui::Popup::menu(&resp).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (k, source) in all.iter().enumerate() {
            if ui.selectable_label(k == now, &source.name).clicked() {
                to = Some(k);
                ui.close();
            }
        }
    });
    to
}

/// Everything there is to move, under its headings.
fn dests(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, n: u32, now: usize, wires: &Wires<'_>) {
    let b = board();
    let resp = button(desk, ui, rect, b.dest(n), &b.dests[now].name, false);
    let mut to = None;
    egui::Popup::menu(&resp).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let offered: Vec<bool> = {
            let at = |id: u32| desk.value(id);
            let all = b.dests.iter().enumerate();
            all.map(|(k, d)| k == now || d.offered(at)).collect()
        };
        let mut headings: Vec<&str> = Vec::new();
        for (d, _) in b.dests.iter().zip(&offered).filter(|(_, o)| **o) {
            if !headings.contains(&d.under.as_str()) {
                headings.push(&d.under);
            }
        }
        for heading in headings {
            let mut rows = |ui: &mut Ui| {
                for (k, d) in b
                    .dests
                    .iter()
                    .enumerate()
                    .filter(|(k, d)| offered[*k] && d.under == heading)
                {
                    let name = d.name.strip_prefix(heading).unwrap_or(&d.name);
                    let name = d.name.split_once(": ").map_or(name, |n| n.1);
                    if ui.selectable_label(k == now, name).clicked() {
                        to = Some(k);
                        ui.close();
                    }
                }
            };
            if heading.is_empty() {
                rows(ui);
                continue;
            }
            ui.menu_button(heading, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| rows(ui));
            });
        }
    });
    if let Some(k) = to {
        // As far as a new one would go, if it is measured in something else.
        let (old, new) = (&b.dests[now], &b.dests[k]);
        let mut all = vec![(b.dest(n), k as f32)];
        if old.measure != new.measure || desk.value(b.amount(n)) == 0.0 {
            all.push((b.amount(n), new.amount(new.usual)));
        }
        all.extend(wires.wakes(desk, k));
        desk.set(&all);
    }
}

/// How far: a bar from the middle, dragged up and down or sideways as a knob is.
fn amount(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, n: u32, to: usize) {
    let param = board().amount(n);
    let was = desk.value(param);
    // The tag along the bottom has it too.
    desk.twice = true;
    let resp = ui.interact(rect, desk.id(param), Sense::click_and_drag());
    a11y::slider(&resp, format!("Slot {} amount", n + 1), was.into());
    let v = desk.turn(ui, &resp, param, was);
    desk.menu(&resp, param, Unit::Percent);
    desk.twice = false;
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(3), theme::slot());
    let middle = rect.center().x;
    let far = middle + 0.5 * (rect.width() - 2.0) * v.clamp(-1.0, 1.0);
    let bar = Rect::from_x_y_ranges(
        middle.min(far)..=middle.max(far),
        rect.shrink(2.0).y_range(),
    );
    p.rect_filled(bar, CornerRadius::same(1), desk.accent.gamma_multiply(0.4));
    let dest = &board().dests[to];
    let said = dest.say(dest.reach(v));
    small(
        p,
        rect.center(),
        Align2::CENTER_CENTER,
        &said,
        theme::text(),
    );
    resp.on_hover_cursor(egui::CursorIcon::ResizeVertical);
}

/// How the source is bent, as a little picture.
fn bends(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, param: u32) {
    let was = desk.value(param);
    let resp = ui.interact(rect, desk.id(param), Sense::click_and_drag());
    a11y::slider(&resp, &desk.info(param).name, was.into());
    let v = desk.turn(ui, &resp, param, was);
    desk.menu(&resp, param, Unit::Percent);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(3), theme::slot());
    let inner = rect.shrink(3.0);
    let k = bend_of(v);
    let at = |x: f32| {
        let y = bent(x, k);
        pos2(
            inner.min.x + x * inner.width(),
            inner.max.y - y * inner.height(),
        )
    };
    let line = (0..=12).map(|k| at(k as f32 / 12.0)).collect();
    let ink = if v == 0.0 {
        theme::text_dim()
    } else {
        desk.accent
    };
    plot::fine_line(p, line, Stroke::new(1.3, ink));
    resp.on_hover_cursor(egui::CursorIcon::ResizeVertical)
        .on_hover_text(
            "How it is bent: over nothing it does little until late, under it nearly all at once",
        );
}
