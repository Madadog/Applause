//! **Where things go**, in a window whose pages are laid out by hand: the
//! boxes, rows and cells they are made of, and a list to pick from that takes up
//! no more than its own height.

use egui::{
    pos2, vec2, Align, Align2, CornerRadius, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Ui,
    UiBuilder,
};

use super::controls::{small, NAME, VALUE};
use super::desk::{Desk, Unit};
use super::wires::Wires;
use crate::{a11y, theme};

pub const GAP: f32 = 6.0;
/// What a knob takes up here.
pub const CELL: egui::Vec2 = vec2(46.0, 60.0);
/// The edge of a panel, and the row its name is in.
pub const EDGE: f32 = 8.0;
pub const TITLE: f32 = 21.0;

/// A box, and what is left of it under the row for its name.
pub fn panel(ui: &Ui, rect: Rect, title: &str) -> Rect {
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(5),
        theme::row_alt(),
        Stroke::new(1.0, theme::grid()),
        StrokeKind::Inside,
    );
    if !title.is_empty() {
        let at = pos2(rect.min.x + EDGE, rect.min.y + TITLE * 0.5);
        let font = egui::FontId::proportional(NAME + 0.5);
        p.text(at, Align2::LEFT_CENTER, title, font, theme::text());
    }
    Rect::from_min_max(
        rect.min + vec2(EDGE, TITLE + 1.0),
        rect.max - vec2(EDGE, EDGE - 2.0),
    )
}

/// A row to put controls in, from its left or from its right.
pub fn row(ui: &mut Ui, rect: Rect, from: Align, add: impl FnOnce(&mut Ui)) {
    let layout = match from {
        Align::Max => Layout::right_to_left(Align::Center),
        _ => Layout::left_to_right(Align::Center),
    };
    let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(layout));
    row.spacing_mut().item_spacing = vec2(4.0, 0.0);
    add(&mut row);
}

/// The row a panel's name is in.
pub fn title(ui: &mut Ui, panel: Rect, from: Align, add: impl FnOnce(&mut Ui)) {
    let rect = Rect::from_min_max(
        panel.min + vec2(EDGE - 2.0, 1.0),
        pos2(panel.max.x - EDGE + 2.0, panel.min.y + TITLE + 1.0),
    );
    row(ui, rect, from, add);
}

/// `n` places side by side in `rect`, so wide; the last has what is left.
pub fn split<const N: usize>(rect: Rect, widths: [f32; N]) -> [Rect; N] {
    let mut x = rect.min.x;
    let mut at = 0;
    widths.map(|w| {
        at += 1;
        let to = if at == N { rect.max.x } else { x + w };
        let one = Rect::from_x_y_ranges(x..=to.max(x), rect.y_range());
        x = to + GAP;
        one
    })
}

/// The top of `rect`, so high, and what is under it.
pub fn top(rect: Rect, high: f32) -> (Rect, Rect) {
    let y = (rect.min.y + high).min(rect.max.y);
    let under = (y + 3.0).min(rect.max.y);
    (
        Rect::from_min_max(rect.min, pos2(rect.max.x, y)),
        Rect::from_min_max(pos2(rect.min.x, under), rect.max),
    )
}

/// The `k`th of `n` knobs across the bottom of `rect`.
pub fn cell(rect: Rect, k: usize, n: usize) -> Rect {
    let wide = rect.width() / n.max(1) as f32;
    let left = pos2(rect.min.x + k as f32 * wide, rect.max.y - CELL.y);
    Rect::from_min_size(left, vec2(wide, CELL.y))
}

/// The part of `rect` over a row of knobs.
pub fn over(rect: Rect) -> Rect {
    Rect::from_min_max(rect.min, rect.max - vec2(0.0, CELL.y + 3.0))
}

/// A knob: its number, its name on the face, how it is written, and what there
/// is to say about it.
pub type Knob<'a> = (u32, &'a str, Unit, &'a str);

/// What can stand in a row of knobs.
pub enum Item<'a> {
    Knob(Knob<'a>),
    /// A list to pick from, with its name over it.
    List(u32, &'a str),
    Switch(u32, &'a str),
    /// A knob with a list where its name would be: what there is so much of.
    /// While that is the first in the list, which is nothing, there is no knob,
    /// and the list says this instead.
    Of(u32, Knob<'a>, &'a str),
    /// Room for something that is not there as things stand.
    Gap,
}

/// Knobs across the bottom of `rect`.
pub fn knobs(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    all: &[Knob<'_>],
    wires: &Wires<'_>,
) {
    for (k, one) in all.iter().enumerate() {
        knob(desk, ui, cell(rect, k, all.len()), one, wires);
    }
}

/// Anything across the bottom of `rect`, each with so much of its width.
pub fn items(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    all: &[(f32, Item<'_>)],
    wires: &Wires<'_>,
) {
    let whole: f32 = all.iter().map(|a| a.0).sum();
    let mut x = rect.min.x;
    let y = rect.max.y - CELL.y;
    for (part, item) in all {
        let wide = rect.width() * part / whole.max(0.01);
        let place = Rect::from_min_size(pos2(x, y), vec2(wide, CELL.y));
        x += wide;
        match item {
            Item::Gap => {}
            Item::Knob(k) => knob(desk, ui, place, k, wires),
            Item::List(param, name) => {
                choice(desk, ui, place.with_min_x(place.min.x + 2.0), *param, name);
            }
            Item::Switch(param, name) => {
                let line = Rect::from_min_size(place.min + vec2(2.0, 16.0), vec2(wide, 22.0));
                row(ui, line, Align::Min, |ui| {
                    desk.switch(ui, *param, name);
                });
            }
            Item::Of(which, k, nothing) => {
                if desk.value(*which) >= 0.5 {
                    knob(desk, ui, place, k, wires);
                }
                let line = Rect::from_min_size(place.min - vec2(-2.0, 4.0), vec2(wide - 4.0, 18.0));
                row(ui, line, Align::Min, |ui| {
                    ui.spacing_mut().interact_size.y = 16.0;
                    list_that(desk, ui, *which, "", wide - 6.0, "", nothing)
                });
            }
        }
    }
}

/// A line between the knobs before `x` and those after it, in a row of them
/// along the bottom of `rect`.
pub fn divide(ui: &Ui, rect: Rect, x: f32) {
    let y = rect.max.y - CELL.y + 6.0..=rect.max.y - 6.0;
    ui.painter().vline(x, y, Stroke::new(1.0, theme::grid()));
}

pub fn knob(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    (param, name, unit, about): &Knob<'_>,
    wires: &Wires<'_>,
) {
    let resp = wires.knob(desk, ui, rect, *param, name, *unit);
    if !about.is_empty() {
        resp.on_hover_text(*about);
    }
}

/// A list that drops down, in one row and without a name over it. The menu that
/// every control has is on `name`, which is written before it.
pub fn list(desk: &mut Desk<'_, '_>, ui: &mut Ui, param: u32, name: &str, width: f32) {
    list_that(desk, ui, param, name, width, "", "");
}

/// The same in a row that is filled from its right.
pub fn list_after(desk: &mut Desk<'_, '_>, ui: &mut Ui, param: u32, name: &str, width: f32) {
    list(desk, ui, param, "", width);
    named(desk, ui, param, name);
}

/// The same with something to say about what is picked, and what to call the
/// first of them, if that is nothing.
pub fn list_that(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    param: u32,
    name: &str,
    width: f32,
    about: &str,
    nothing: &str,
) {
    if !name.is_empty() {
        named(desk, ui, param, name);
    }
    let info = desk.info(param);
    let now = desk.value(param);
    let label = info.choice_at(now).map_or("", |(_, l)| l.as_str());
    let said = match nothing {
        "" => RichText::new(label),
        _ if now >= 0.5 => RichText::new(label),
        nothing => RichText::new(nothing).color(theme::text_dim()),
    };
    let mut to = None;
    let combo = egui::ComboBox::from_id_salt(("face choice", desk.instance.id.get(), param))
        .selected_text(said.size(VALUE))
        .width(width - 8.0)
        .height(520.0);
    let dim = desk.dim;
    let resp = ui
        .add_enabled_ui(!dim, |ui| {
            combo.show_ui(ui, |ui| to = choices(ui, info, now)).response
        })
        .inner;
    super::retro::named(&resp, &info.name, label);
    if !about.is_empty() {
        resp.on_hover_text(about);
    }
    if let Some(v) = to {
        desk.set(&[(param, v)]);
    }
}

/// What is in it: under headings side by side, if it has any.
fn choices(ui: &mut Ui, info: &applause_session::ParamInfo, now: f32) -> Option<f32> {
    let is = |v: f32| info.choice_at(now).is_some_and(|(n, _)| *n == v);
    if info.groups.is_empty() {
        let mut to = None;
        for (v, label) in &info.choices {
            if ui.selectable_label(is(*v), label).clicked() {
                to = Some(*v);
            }
        }
        return to;
    }
    let family = |v: f32| info.group_of(v).map_or("", |g| info.groups[g].1.as_str());
    let order: Vec<&str> = info.groups.iter().map(|g| g.1.as_str()).collect();
    let all: Vec<_> = info
        .choices
        .iter()
        .map(|(v, l)| (family(*v), l.as_str()))
        .collect();
    let at = info.choices.iter().position(|(v, _)| is(*v));
    let picked = super::families::pick(ui, 20, &order, &all, at)?;
    Some(info.choices[picked].0)
}

/// A name that has the menu of what stands after it.
pub fn named(desk: &mut Desk<'_, '_>, ui: &mut Ui, param: u32, name: &str) {
    let font = egui::FontId::proportional(NAME);
    let galley = ui
        .painter()
        .layout_no_wrap(name.into(), font, theme::text_dim());
    let (rect, _) = ui.allocate_exact_size(vec2(galley.size().x + 2.0, 16.0), Sense::hover());
    let resp = ui.interact(rect, desk.id(param).with("name"), Sense::click());
    a11y::button(&resp, format!("{}: more", desk.info(param).name));
    let ink = match desk.dim {
        true => theme::text_dim().gamma_multiply(0.4),
        false => theme::text_dim(),
    };
    let at = rect.left_center() - vec2(0.0, 0.5);
    small(ui.painter(), at, Align2::LEFT_CENTER, name, ink);
    desk.menu(&resp, param, Unit::Plain);
}

/// A list of its own in `rect` with the name over it, as the knobs beside it
/// have theirs.
pub fn choice(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, param: u32, name: &str) {
    let mut place = ui.new_child(UiBuilder::new().max_rect(rect));
    place.spacing_mut().button_padding = vec2(4.0, 1.0);
    desk.choice(&mut place, param, name, rect.width() - 6.0);
}

/// One of a few pages, side by side; the one that is open is lit.
pub fn tabs(desk: &Desk<'_, '_>, ui: &mut Ui, what: &str, names: &[&str], open: &mut usize) {
    // From the right they come backwards.
    let back = ui.layout().prefer_right_to_left();
    for k in 0..names.len() {
        let k = if back { names.len() - 1 - k } else { k };
        let id = desk.id_of((what.to_owned(), k));
        let said = format!("{what} {}", names[k]);
        if desk
            .press(ui, id, names[k], said.trim(), *open == k)
            .clicked()
        {
            *open = k;
        }
    }
}

/// The dimmer of two inks for something that is `off`.
pub fn faded(colour: egui::Color32, off: bool) -> egui::Color32 {
    match off {
        true => colour.gamma_multiply(0.4),
        false => colour,
    }
}

/// How far from `set` something is that is moved, if it is far enough to see.
pub fn moved(is: Option<f32>, set: f32) -> Option<f32> {
    is.filter(|x| (x - set).abs() > 0.005)
}
